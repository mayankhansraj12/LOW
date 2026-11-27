import LowModels
import LowProtocol
import SwiftUI

/// First run. (Package S6.)
public struct OnboardingView: View {
    let model: OnboardingModel

    public init(model: OnboardingModel) {
        self.model = model
    }

    public var body: some View {
        ContentUnavailableView(
            "Welcome to LOW", systemImage: "sparkles",
            description: Text("Onboarding is not built yet."))
    }
}
