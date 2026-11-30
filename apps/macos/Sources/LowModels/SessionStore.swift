import Foundation
import LowClient
import LowProtocol
import Observation

/// The session models the app keeps (ui-spec 7.8, 10.2): the one on screen, attached, and
/// the most recent others, detached but kept with their cells so going back is instant (it
/// attaches again for the latest state). Three are kept, one in low-memory mode.
///
/// Showing a session is `session.open` (resume) unless the host already has it open, then
/// `session.attach`; leaving it is `session.detach`, and its engine keeps running.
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
    @ObservationIgnored private var keepOverride: Int?
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
    }

    /// How many session models to keep: 3, or 1 in low-memory mode (10.3).
    public var keep: Int {
        get { keepOverride ?? (env.info.lowMemory ? 1 : 3) }
        set { keepOverride = max(1, newValue) }
    }

    public func model(for id: SessionID) -> SessionModel? {
        models[id]
    }

    /// The host has the session open (this app opened it, or `session_opened` said so).
    public func markOpened(_ id: SessionID) {
        opened.insert(id)
    }

    /// Open (resume) the session if the host does not have it open, and attach to it.
    public func show(_ id: SessionID, project: ProjectID) async throws -> SessionModel {
        try await open(id, project: project)
        let model: SessionModel
        if let existing = models[id] {
            model = existing
        } else {
            model = SessionModel(id: id, client: client, env: env)
            models[id] = model
            didMake?(model)
        }
        recent.removeAll { $0 == id }
        recent.append(id)
        if model.attachState != .attached {
            do {
                try await model.attach()
            } catch let error as LowError where error.kind == .unknownSession {
                // The host no longer has it open (it restarted, or closed it): resume it.
                opened.remove(id)
                try await open(id, project: project)
                try await model.attach()
            }
        }
        await evict(keeping: id)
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
                await model.detach()
            }
        }
    }

    /// The session left the screen: stop its updates, keep its model.
    public func leave(_ id: SessionID) async {
        guard let model = models[id] else { return }
        willLeave?(model)
        await model.detach()
    }

    /// Close the session in the host and forget its model: a session that never had a
    /// message, left for one in another profile.
    public func close(_ id: SessionID) async {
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
            models[update.id]?.apply(update)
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
            if let model = models.removeValue(forKey: id) { willLeave?(model) }
            recent.removeAll { $0 == id }
        default:
            break
        }
    }
}
