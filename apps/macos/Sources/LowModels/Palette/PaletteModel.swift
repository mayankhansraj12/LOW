import Foundation
import LowClient
import LowProtocol
import Observation

/// The Cmd+K command palette: actions, sessions, projects and slash commands, filtered as
/// you type. (Package S9.)
@MainActor @Observable public final class PaletteModel: AppPart {
    public var query = ""

    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
    }

    public func apply(_ event: HostEvent) {}
}
