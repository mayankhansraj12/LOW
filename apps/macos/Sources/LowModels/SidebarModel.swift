import Foundation
import LowClient
import LowProtocol
import Observation

/// The sidebar's own state: search, expanded projects, unread marks. (Package S2.)
@MainActor @Observable public final class SidebarModel: AppPart {
    public var search = ""
    public var expanded: Set<ProjectID> = []

    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
    }

    public func apply(_ event: HostEvent) {}
}
