import Foundation
import LowClient
import LowProtocol
import Observation

/// The status bar and the context meter. (Package S4.)
@MainActor @Observable public final class StatusModel: SessionPart {
    public private(set) var status: Status?

    @ObservationIgnored private let session: SessionID
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(session: SessionID, client: any LowClient, env: AppEnvironment) {
        self.session = session
        self.client = client
        self.env = env
    }

    public var busy: Bool { status?.busy ?? false }

    public func reset(_ state: SessionState) {
        status = state.status
    }

    public func apply(_ update: SessionUpdate) {
        if let status = update.status { self.status = status }
    }
}
