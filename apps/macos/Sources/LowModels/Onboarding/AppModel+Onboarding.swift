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
            if onboarding.pendingProject != nil { takeFirstMessage() }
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
            await sendFirstMessage(to: opened.id)
        case .problem(let text):
            toast(text, level: .error)
        }
    }

    /// The chat area's composer while the first session waits for its model's download:
    /// nil when no session waits.
    public var waitingComposer: ComposerModel? {
        guard onboarding.pendingProject != nil, case .downloading? = onboarding.banner else {
            return nil
        }
        return firstMessage
    }

    /// Onboarding finished before its model's download did: the chat area takes the first
    /// message meanwhile. Once one is held, the composer says why it takes no more: the
    /// banner's own words.
    public func takeFirstMessage() {
        let composer = ComposerModel(session: "first-message", client: client, env: env)
        composer.holdsMessage = true
        composer.appUnavailable = { [weak self, weak composer] in
            guard composer?.held != nil, let banner = self?.onboarding.banner else { return nil }
            return banner.text
        }
        firstMessage = composer
    }

    /// The first session opened: the message held is sent; a draft not sent moves to its
    /// composer.
    public func sendFirstMessage(to id: SessionID) async {
        guard let first = firstMessage else { return }
        firstMessage = nil
        guard let composer = sessions.model(for: id)?.composer else { return }
        if let text = first.held {
            do {
                _ = try await composer.send(text)
            } catch {
                toast(error)
            }
        } else if !first.draft.isEmpty {
            composer.draft = first.draft
        }
    }

    /// Onboarding again: "Set up a model", the button of the banner after "Skip for now",
    /// at the model step; "Run setup again" in Settings › Advanced at the welcome.
    public func reopenOnboarding(at step: OnboardingModel.Step = .model) {
        onboarding.reopen(at: step)
        route = .onboarding
    }
}
