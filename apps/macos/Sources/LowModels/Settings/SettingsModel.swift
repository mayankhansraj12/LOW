import Foundation
import LowClient
import LowProtocol
import Observation

/// The Settings window's pages: config.toml, keys, rules, themes. (Package S6.)
@MainActor @Observable public final class SettingsModel: AppPart {
    public private(set) var settings: Settings?
    public private(set) var keys: [KeyStatus] = []

    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
    }

    public func load() async throws {
        settings = try await client.settings()
        keys = try await client.keyStatus()
    }

    public func apply(_ event: HostEvent) {}
}
