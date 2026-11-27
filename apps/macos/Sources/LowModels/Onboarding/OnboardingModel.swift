import Foundation
import LowClient
import LowProtocol
import Observation

/// First run: welcome; where the model runs (this computer, a cloud key, an own server);
/// project and mode. (Package S6.)
@MainActor @Observable public final class OnboardingModel: AppPart {
    public enum Step: Int, Sendable, CaseIterable {
        case welcome
        case model
        case project
    }

    public var step: Step = .welcome

    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
    }

    public func apply(_ event: HostEvent) {}
}
