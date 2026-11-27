import Foundation
import LowClient
import LowProtocol
import Observation

/// The session models the app keeps: the one on screen, attached, and the most recent
/// others, detached but kept with their cells so going back is instant. (Package S2.)
@MainActor @Observable public final class SessionStore: AppPart {
    public private(set) var models: [SessionID: SessionModel] = [:]
    /// Most recently shown last.
    public private(set) var recent: [SessionID] = []
    /// How many session models to keep.
    public var keep = 3

    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
    }

    public func model(for id: SessionID) -> SessionModel? {
        models[id]
    }

    /// Open (resume) the session if needed and attach to it.
    public func show(_ id: SessionID, project: ProjectID) async throws -> SessionModel {
        let model: SessionModel
        if let existing = models[id] {
            model = existing
        } else {
            _ = try await client.openSession(.resume(project: project, id: id))
            model = SessionModel(id: id, client: client, env: env)
            models[id] = model
        }
        recent.removeAll { $0 == id }
        recent.append(id)
        if model.attachState != .attached {
            try await model.attach()
        }
        while recent.count > keep {
            if let old = models.removeValue(forKey: recent.removeFirst()) {
                await old.detach()
            }
        }
        return model
    }

    /// The session left the screen: stop its updates, keep its model.
    public func leave(_ id: SessionID) async {
        await models[id]?.detach()
    }

    public func apply(_ event: HostEvent) {
        switch event {
        case .session(let update):
            models[update.id]?.apply(update)
        case .term(let frame):
            models[frame.id]?.apply(frame)
        case .app(.sessionClosed(let id)):
            models.removeValue(forKey: id)
            recent.removeAll { $0 == id }
        default:
            break
        }
    }
}
