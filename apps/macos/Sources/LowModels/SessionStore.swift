import Foundation
import LowClient
import LowProtocol
import Observation

/// The session models the app keeps (ui-spec 7.8, 10.2): the one on screen, and the most
/// recent others, attached but parked (`session.visible` false) with their cells, so going
/// back to one shows it as it was left and resets nothing: the host sends one update with
/// what changed meanwhile. Five are kept, one in low-memory mode, where a session left is
/// detached.
///
/// Showing a session that is not kept is `session.open` (resume) unless the host already has
/// it open, then `session.attach`. Its engine keeps running when it is left.
@MainActor @Observable public final class SessionStore: AppPart {
    public private(set) var models: [SessionID: SessionModel] = [:]
    /// Most recently shown last.
    public private(set) var recent: [SessionID] = []

    /// Sessions open in the host: this app opened them, or the host said so.
    @ObservationIgnored public private(set) var opened: Set<SessionID> = []
    /// The model of each session the host said it opened (`session_opened`), until it
    /// closes: who uses a local model.
    @ObservationIgnored public private(set) var openModels: [SessionID: String] = [:]
    /// Called with a model just made, before it attaches: the shell restores its view and
    /// draft.
    @ObservationIgnored public var didMake: (@MainActor (SessionModel) -> Void)?
    /// Called with a model that leaves the screen or memory: the shell keeps its draft.
    @ObservationIgnored public var willLeave: (@MainActor (SessionModel) -> Void)?
    /// The sub-agent sheet that is open (`AppModel.agentSheet`): the updates for its
    /// sub-agent's own session id go to it, and to no session model.
    @ObservationIgnored weak var agentSheet: AgentSheetModel?
    @ObservationIgnored private var keepOverride: Int?
    /// The park or detach of each session left, while it is on its way: showing the session
    /// again waits for it, so the host sees them in order.
    @ObservationIgnored private var leaves: [SessionID: Task<Void, Never>] = [:]
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
    }

    /// `[limits] kept_sessions` and `[low_memory] kept_sessions` of the token file (LowUI's
    /// tokens, which this package cannot see; a test keeps them equal to tokens.toml).
    public static let keptSessions = 5
    public static let keptSessionsLowMemory = 1
    /// The most cells an attach asks for to keep what a model held (the host's page limit
    /// is 500; an attach takes more).
    public static let attachMost = 1000

    /// How many session models to keep: five, or one in low-memory mode (10.3).
    public var keep: Int {
        get {
            keepOverride
                ?? (env.info.lowMemory ? Self.keptSessionsLowMemory : Self.keptSessions)
        }
        set { keepOverride = max(1, newValue) }
    }

    public func model(for id: SessionID) -> SessionModel? {
        models[id]
    }

    /// The host has the session open (this app opened it, or `session_opened` said so).
    public func markOpened(_ id: SessionID) {
        opened.insert(id)
    }

    /// Show a session. Its model is made first, so a session not kept shows its own screen
    /// (skeletons) at once. A kept one that is parked is shown again with
    /// `session.visible` true and nothing else; when the host no longer has its view
    /// (`not_attached`, `unknown_session`), and for any session not attached, the session is
    /// opened (resumed) if the host does not have it open, and attached with enough cells
    /// to keep what the model holds (`min(max(window, held), 1000)`).
    public func show(_ id: SessionID, project: ProjectID) async throws -> SessionModel {
        let model = models[id] ?? make(id)
        recent.removeAll { $0 == id }
        recent.append(id)
        if let leaving = leaves.removeValue(forKey: id) { await leaving.value }
        if model.isParked, model.attachState == .attached {
            do {
                try await model.unpark()
            } catch let error as LowError where error.kind == .unknownSession {
                opened.remove(id)
            } catch {
                // `not_attached`: its parked view stopped itself. Attached again below.
            }
        }
        if model.attachState != .attached {
            model.showing()
            let window = min(
                max(env.info.window, model.transcript.cells.count), Self.attachMost)
            try await open(id, project: project)
            do {
                try await model.attach(window: window)
            } catch let error as LowError where error.kind == .unknownSession {
                // The host no longer has it open (it restarted, or closed it): resume it.
                opened.remove(id)
                try await open(id, project: project)
                try await model.attach(window: window)
            }
        }
        await evict(keeping: id)
        return model
    }

    private func make(_ id: SessionID) -> SessionModel {
        let model = SessionModel(id: id, client: client, env: env)
        models[id] = model
        didMake?(model)
        return model
    }

    private func open(_ id: SessionID, project: ProjectID) async throws {
        guard !opened.contains(id) else { return }
        _ = try await client.openSession(.resume(project: project, id: id))
        opened.insert(id)
    }

    /// Drop the oldest models beyond `keep`, never the one being shown.
    private func evict(keeping current: SessionID) async {
        while recent.count > keep, let old = recent.first(where: { $0 != current }) {
            recent.removeAll { $0 == old }
            if let model = models.removeValue(forKey: old) {
                willLeave?(model)
                await leaves.removeValue(forKey: old)?.value
                await model.detach()
            }
        }
    }

    /// The session left the screen, and its model is kept: parked, or detached when only
    /// one is kept (low-memory mode). Left at its end, its transcript is cut back to the
    /// attach window.
    public func leave(_ id: SessionID) async {
        await leaving(id)?.value
    }

    /// `leave` starts: the model is parked (or detached) at once, and the task sends the
    /// request, so the caller need not wait for the host.
    @discardableResult public func leaving(_ id: SessionID) -> Task<Void, Never>? {
        guard let model = models[id] else { return nil }
        willLeave?(model)
        let task: Task<Void, Never>?
        if keep > 1 {
            task = model.parking()
        } else {
            model.transcript.left(window: env.info.window)
            task = model.detaching()
        }
        if let task { leaves[id] = task }
        return task
    }

    /// Close the session in the host and forget its model: a draft left behind (a new
    /// session with nothing said in it).
    public func close(_ id: SessionID) async {
        await leaves.removeValue(forKey: id)?.value
        if let model = models.removeValue(forKey: id) {
            willLeave?(model)
            await model.detach()
        }
        recent.removeAll { $0 == id }
        if opened.remove(id) != nil { try? await client.closeSession(id) }
        openModels[id] = nil
    }

    /// A new host started after the old one stopped: nothing is open in it and nothing is
    /// attached. Showing a session opens and attaches it again.
    public func hostRestarted() async {
        opened = []
        openModels = [:]
        for model in models.values where model.attachState != .detached {
            await model.detach()
        }
    }

    /// The open sessions that use a model (`provider/model`): those the host said it
    /// opened with it, and those shown whose status names it now.
    public func sessions(using model: String) -> Set<SessionID> {
        var ids = Set(openModels.filter { $0.value == model }.keys)
        for (id, session) in models where opened.contains(id) {
            if session.composer.model == model {
                ids.insert(id)
            } else if !session.composer.model.isEmpty {
                ids.remove(id)
            }
        }
        return ids
    }

    /// The models in the order they were shown, the current one last.
    public var recentModels: [SessionModel] {
        recent.compactMap { models[$0] }
    }

    public func apply(_ event: HostEvent) {
        switch event {
        case .session(let update):
            if let sheet = agentSheet, sheet.takes(update.id, known: models[update.id] != nil) {
                sheet.apply(update)
            } else {
                models[update.id]?.apply(update)
            }
        case .term(let frame):
            models[frame.id]?.apply(frame)
        case .termExit(let exit):
            // The host closed the terminal view already; show the rich view again.
            models[exit.id]?.viewMode = .rich
        case .app(.sessionOpened(let id, _, let model)):
            opened.insert(id)
            openModels[id] = model
        case .app(.sessionClosed(let id)):
            opened.remove(id)
            openModels[id] = nil
            leaves[id] = nil
            if let model = models.removeValue(forKey: id) { willLeave?(model) }
            recent.removeAll { $0 == id }
        default:
            break
        }
    }
}
