import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// Step 2's ChatGPT plan, played from `auth_chatgpt.jsonl` (plan-chatgpt-signin 3.4):
/// "Continue with ChatGPT" starts a `sign_in` job, its page opens once in the browser,
/// Cancel stops it, a sign-in that finishes shows the account and lists the plan's
/// models, and Continue makes one of them the default without storing anything.
@MainActor
@Suite("Onboarding: the ChatGPT plan")
struct OnboardingChatGPTTests {
    static let firstPage = "http://127.0.0.1:49152/auth/start?a=Zk3vQ0pXr1cT9w"
    static let secondPage = "http://127.0.0.1:49153/auth/start?a=Qm8sLx2nVd0aYe"

    private func opened(_ h: OnboardingHarness) throws -> [String] {
        let urls = try #require(h.env.urls as? RecordingURLOpener)
        return urls.opened.map(\.absoluteString)
    }

    @Test("sign in: the page opens once, Cancel stops it, and the account lists its models")
    func signIn() async throws {
        let h = try OnboardingHarness(fixture: "auth_chatgpt")
        h.model.getStarted()
        h.model.choose(.cloud)
        await h.drain()
        let cloud = h.model.cloud
        #expect(cloud.provider == .chatgpt, "the first provider")
        #expect(cloud.provider.keyPage == nil)
        #expect(cloud.account == nil, "nobody has signed in")
        #expect(cloud.canSignIn && !cloud.canTest && !cloud.canChooseModel)
        #expect(!h.model.canContinue)

        await cloud.startSignIn()
        await h.drain()
        #expect(cloud.isSigningIn)
        #expect(try opened(h) == [Self.firstPage], "once")
        cloud.reopenSignInPage()
        #expect(try opened(h) == [Self.firstPage, Self.firstPage], "Open the page again")

        cloud.cancelSignIn()
        await h.drain()
        #expect(h.host.params(of: "jobs.cancel") == [["job": 1]])
        #expect(cloud.signIn == .idle)
        #expect(cloud.signInError == nil, "a cancel is not an error")

        await cloud.startSignIn()
        await h.drain()
        #expect(try opened(h) == [Self.firstPage, Self.firstPage, Self.secondPage])
        #expect(cloud.signIn == .idle)
        #expect(cloud.account?.email == "ada@example.com")
        #expect(cloud.accountText == "Signed in as ada@example.com")
        #expect(cloud.firstTime)
        #expect(cloud.welcome, "the first-time dialog")
        cloud.dismissWelcome()
        #expect(!cloud.welcome)
        #expect(cloud.passed)
        #expect(cloud.models.map(\.id) == ["gpt-6.2-sol", "gpt-6.1-sol"])
        #expect(cloud.model == "gpt-6.2-sol", "the list's default")
        #expect(h.model.canContinue)
        #expect(
            h.jobSpecs == [
                ["kind": "sign_in", "provider": "chatgpt"],
                ["kind": "sign_in", "provider": "chatgpt"],
                ["kind": "list_models", "provider": "chatgpt"],
            ])

        cloud.chooseModel("gpt-6.1-sol")
        h.host.on(RPC.SettingsSet.self) { _ in Empty() }
        await h.model.continueToProject()
        #expect(h.model.step == .project)
        #expect(h.settings["default_model"] == "chatgpt/gpt-6.1-sol")
        #expect(h.host.params(of: "keys.set").isEmpty, "nothing to store: the host has it")
    }

    @Test("an account signed in already is used: its models are listed at once")
    func signedInAlready() async throws {
        let h = try OnboardingHarness(fixture: nil)
        let jobs = ScriptedJobs(on: h.host)
        let account = Account(
            state: .signedIn, label: "ada@example.com", email: "ada@example.com",
            planUsage: true)
        h.host.reply(
            RPC.KeysStatus.self,
            with: KeyList(keys: [
                KeyStatus(provider: "chatgpt", source: .keychain, account: account)
            ]))
        h.model.getStarted()
        h.model.choose(.cloud)
        await h.drain()
        #expect(h.model.cloud.accountText == "Signed in as ada@example.com")
        #expect(jobs.specs == [.listModels(provider: "chatgpt")])
        #expect(!h.model.cloud.firstTime)
    }

    @Test("a failed sign-in shows the host's words, and Register again signs in afresh")
    func failed() async throws {
        let h = try OnboardingHarness(fixture: nil)
        let jobs = ScriptedJobs(on: h.host)
        h.host.reply(RPC.KeysStatus.self, with: KeyList(keys: []))
        h.model.getStarted()
        h.model.choose(.cloud)
        await h.drain()
        let cloud = h.model.cloud
        await cloud.startSignIn()
        let timedOut =
            "Sign-in timed out. Try again. If the browser showed an error from OpenAI, choose "
            + "Register again."
        let spec = try #require(jobs.specs.first)
        h.host.emit(.job(ScriptedJobs.job(1, spec, .failed, message: timedOut)))
        await h.drain()
        #expect(cloud.signInError == timedOut)
        #expect(!h.model.canContinue)
        #expect(try opened(h).isEmpty, "no page was given")

        await cloud.startSignIn(fresh: true)
        #expect(jobs.specs.last == .signIn(provider: "chatgpt", fresh: true))
        #expect(cloud.signInError == nil)
    }

    @Test("a sign-in without plan use says so and offers to enable it")
    func planUseOff() async throws {
        let h = try OnboardingHarness(fixture: nil)
        let jobs = ScriptedJobs(on: h.host)
        h.host.reply(RPC.KeysStatus.self, with: KeyList(keys: []))
        h.model.getStarted()
        h.model.choose(.cloud)
        await h.drain()
        let cloud = h.model.cloud
        await cloud.startSignIn()
        let spec = try #require(jobs.specs.first)
        let account = Account(
            state: .signedIn, label: "ada@example.com", email: "ada@example.com",
            planUsage: false)
        h.host.emit(
            .job(
                ScriptedJobs.job(
                    1, spec, .done, message: "Signed in as ada@example.com",
                    result: .signIn(SignInResult(provider: "chatgpt", account: account)))))
        await h.drain()
        let off =
            "Signed in as ada@example.com, but ChatGPT plan use isn't enabled for LOW. Enable "
            + "it, or use an API key."
        #expect(cloud.signInError == off)
        #expect(!cloud.passed && !h.model.canContinue)
        #expect(jobs.specs.count == 1, "no model list without plan use")

        await cloud.startSignIn(consent: true)
        #expect(jobs.specs.last == .signIn(provider: "chatgpt", consent: true))
    }

    @Test("a page that is not on this computer is never opened")
    func foreignPage() async throws {
        let h = try OnboardingHarness(fixture: nil)
        let jobs = ScriptedJobs(on: h.host)
        h.host.reply(RPC.KeysStatus.self, with: KeyList(keys: []))
        h.model.getStarted()
        h.model.choose(.cloud)
        await h.drain()
        await h.model.cloud.startSignIn()
        let spec = try #require(jobs.specs.first)
        var job = ScriptedJobs.job(1, spec, .running)
        job.openUrl = "https://auth.example.com/authorize?client_id=x"
        h.host.emit(.job(job))
        await h.drain()
        #expect(try opened(h).isEmpty)
        #expect(SignIn.page("http://127.0.0.1:5/auth/start?a=1") != nil)
        #expect(SignIn.page("http://localhost:5/auth/start") == nil)
        #expect(SignIn.page("file:///etc/passwd") == nil)
        #expect(SignIn.page(nil) == nil)
    }

    @Test("choosing another provider cancels the sign-in under way")
    func switchAway() async throws {
        let h = try OnboardingHarness(fixture: nil)
        let jobs = ScriptedJobs(on: h.host)
        h.host.reply(RPC.KeysStatus.self, with: KeyList(keys: []))
        h.model.getStarted()
        h.model.choose(.cloud)
        await h.drain()
        await h.model.cloud.startSignIn()
        #expect(h.model.cloud.isSigningIn)
        h.model.cloud.choose(.anthropic)
        await h.drain()
        #expect(!h.model.cloud.isSigningIn)
        #expect(h.host.params(of: "jobs.cancel") == [["job": 1]])
        #expect(jobs.specs.count == 1)
    }
}
