import Foundation
import LowClient
import LowProtocol
import Observation

/// The inspector: changed files, the plan, the context and the model. (Package S5.)
@MainActor @Observable public final class InspectorModel: SessionPart {
    public private(set) var changes: [ChangedFile] = []
    public private(set) var todos: [Todo] = []
    public private(set) var server: ServerStatus?

    @ObservationIgnored private let session: SessionID
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(session: SessionID, client: any LowClient, env: AppEnvironment) {
        self.session = session
        self.client = client
        self.env = env
    }

    public func diff(of path: String) async throws -> Diff {
        try await client.diff(session, path: path)
    }

    public func reset(_ state: SessionState) {
        changes = state.changes
        todos = state.todos
        server = state.status.server
    }

    public func apply(_ update: SessionUpdate) {
        if let changes = update.changes { self.changes = changes }
        if let todos = update.todos { self.todos = todos }
        if let status = update.status { server = status.server }
    }
}
