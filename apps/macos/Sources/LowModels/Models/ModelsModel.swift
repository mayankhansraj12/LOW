import Foundation
import LowClient
import LowProtocol
import Observation

/// The model manager: installed models, the catalog with fit hints, running servers.
/// (Package S7.)
@MainActor @Observable public final class ModelsModel: AppPart {
    public private(set) var overview: ModelsOverview?

    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
    }

    public func load() async throws {
        overview = try await client.modelsOverview()
    }

    public func apply(_ event: HostEvent) {}
}
