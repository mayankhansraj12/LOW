import Foundation
import LowClient
import LowProtocol
import Observation

/// When to post a notification: a background session finished, failed or needs the user,
/// once per change and never for the selected session while the app is in front.
/// (Package S9.)
@MainActor @Observable public final class NotificationPolicy: AppPart {
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
    }

    public func apply(_ event: HostEvent) {}
}
