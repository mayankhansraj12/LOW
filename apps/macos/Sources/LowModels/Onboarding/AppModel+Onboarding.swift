import Foundation
import LowClient
import LowProtocol

// The glue between onboarding and the app around it, from `AppModel`'s public API only.
// The shell connects it once, in `AppModel.init`:
//
//     onboarding.handoff = { [weak self] in await self?.applyOnboardingHandoff($0) }
//
// and routes to onboarding after `hello` when `OnboardingModel.isNeeded(hello)`.

extension AppModel {
    /// Carry out what onboarding hands over (ui-spec 6.3, "Finishing"): leave for the
    /// workspace, then show the first session; a problem after that is a toast.
    public func applyOnboardingHandoff(_ handoff: OnboardingModel.Handoff) async {
        switch handoff {
        case .workspace:
            route = .workspace
            await refreshProjects()
        case .session(let opened):
            do {
                // A new session may not be listed yet, so it is shown before it is
                // selected.
                _ = try await sessions.show(opened.id, project: opened.project)
            } catch {
                toast("\(error)", level: .error)
            }
            await select(opened.id)
            await refreshSessions(opened.project)
        case .problem(let text):
            toast(text, level: .error)
        }
    }

    /// Onboarding again: "Set up a model", the button of the banner after "Skip for now",
    /// at the model step; "Run setup again" in Settings › Advanced at the welcome.
    public func reopenOnboarding(at step: OnboardingModel.Step = .model) {
        onboarding.reopen(at: step)
        route = .onboarding
    }
}
