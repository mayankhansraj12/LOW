import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// What the app shows around a ChatGPT plan (plan-chatgpt-signin 3.4 and 3.7): the
/// composer's "Using ChatGPT plan · Manage usage", the usage-limit card recognised from the
/// notice's text, the first-time dialog once per account, and "Add another ChatGPT
/// account".
@MainActor
@Suite("ChatGPT plan: badge, limit card, first time, more accounts")
struct ChatGPTPlanTests {
    static let ada = Account(
        state: .signedIn, label: "ada@example.com", email: "ada@example.com", planUsage: true)

    @Test("the composer says when the model uses the plan, and Manage usage opens its page")
    func badge() async throws {
        let host = FakeHost()
        host.reply(
            RPC.KeysStatus.self,
            with: KeyList(keys: [
                KeyStatus(provider: "anthropic", source: .keychain),
                KeyStatus(provider: "chatgpt", source: .keychain, account: Self.ada),
                KeyStatus(
                    provider: "chatgpt-work", source: .missing,
                    account: Account(state: .expired, label: "ada@work.example")),
            ]))
        let urls = RecordingURLOpener()
        var env = try AppEnvironment.testing(hello: DockTestKit.hello())
        env.urls = urls
        let composer = try DockTestKit.composer(
            host, DockTestKit.state(Status(model: "chatgpt/gpt-6.2-sol")), env: env)
        await composer.loadModels()
        #expect(composer.usesChatGPTPlan)
        composer.openUsage()
        #expect(urls.opened == [SignIn.usageURL])

        // An expired account's model does not use the plan.
        let workState = DockTestKit.state(Status(model: "chatgpt-work/gpt-6.2-sol"))
        let work = try DockTestKit.composer(host, workState)
        await work.loadModels()
        #expect(!work.usesChatGPTPlan)

        // A keyed provider's model asks nothing about accounts.
        let keyed = FakeHost()
        let anthropic = try DockTestKit.composer(
            keyed, DockTestKit.state(Status(model: "anthropic/claude-sonnet-5")))
        await anthropic.loadModels()
        #expect(!anthropic.usesChatGPTPlan)
        #expect(!keyed.calls.map(\.method).contains("keys.status"))
    }

    @Test("a notice naming the usage page is a limit card or gets Manage usage")
    func notices() {
        let limit =
            "Usage limit reached. Review your plan or app limit in ChatGPT settings: "
            + "https://chatgpt.com/settings/usage"
        #expect(SignIn.usageNotice(limit) == .limit)
        #expect(
            SignIn.usageNotice("Manage usage at https://chatgpt.com/settings/usage") == .mention)
        #expect(SignIn.usageNotice("Usage limit reached") == nil, "no usage page, no card")
        #expect(SignIn.usageNotice("the key works") == nil)
    }

    @Test("the first-time dialog shows once per account")
    func welcomeOnce() {
        let defaults = MemoryDefaults()
        let first = SignInResult(provider: "chatgpt", account: Self.ada, firstTime: true)
        #expect(SignIn.welcomeOnce(first, defaults: defaults))
        #expect(!SignIn.welcomeOnce(first, defaults: defaults), "not twice")
        let other = SignInResult(
            provider: "chatgpt-work",
            account: Account(state: .signedIn, label: "ada@work.example", planUsage: true),
            firstTime: true)
        #expect(SignIn.welcomeOnce(other, defaults: defaults), "another account")
        let later = SignInResult(provider: "chatgpt", account: Self.ada, firstTime: false)
        #expect(!SignIn.welcomeOnce(later, defaults: MemoryDefaults()))
    }

    @Test("Settings shows the first-time dialog after a first sign-in, until Got it")
    func settingsWelcome() async throws {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("auth_chatgpt"), on: host)
        let model = SettingsModel(client: host, env: .testing())
        host.start { events in
            for event in events { model.apply(event) }
        }
        await model.load()
        await model.signIn("chatgpt")
        await host.settle()
        await model.cancelSignIn("chatgpt")
        await host.settle()
        #expect(model.welcome == nil)
        await model.signIn("chatgpt")
        await host.settle()
        await model.settle()
        #expect(model.welcome == "chatgpt")
        model.dismissWelcome()
        #expect(model.welcome == nil)
    }

    @Test("Add another ChatGPT account saves a chatgpt slot, then signs in to it")
    func addAccount() async throws {
        let host = FakeHost()
        let added = SharedValue(false)
        host.on(RPC.SettingsSet.self) { _ in
            added.set(true)
            return Empty()
        }
        let work = KeyStatus(provider: "work", source: .missing, account: Account(state: .none))
        host.on(RPC.KeysStatus.self) { _ in KeyList(keys: added.value ? [work] : []) }
        let jobs = JobCounter()
        host.on(RPC.JobsStart.self) { start in
            JobStarted(
                job: Job(
                    id: JobID(jobs.next()), spec: start.spec, title: "", state: .running,
                    started: 0, updated: 0))
        }
        let model = SettingsModel(client: host, env: .testing())
        await model.load()
        model.addAccount()
        model.accountDraft?.name = "openai"
        await model.saveAccount()
        #expect(model.accountDraft?.error == "openai is taken already.")
        model.accountDraft?.name = "work space"
        await model.saveAccount()
        #expect(model.accountDraft?.error == "Use letters, digits, - and _ only.")
        #expect(host.params(of: "settings.set").isEmpty)

        model.accountDraft?.name = "work"
        await model.saveAccount()
        #expect(model.accountDraft == nil)
        #expect(
            host.params(of: "settings.set") == [["key": "providers.work.type", "value": "chatgpt"]])
        #expect(model.accounts.map(\.id) == ["chatgpt", "work"])
        #expect(
            host.params(of: "jobs.start").compactMap { $0["spec"] } == [
                ["kind": "sign_in", "provider": "work"]
            ])
        // Only the new account signs in: nothing moves to it on its own.
        #expect(model.isSigningIn("work") && !model.isSigningIn("chatgpt"))
    }

    @Test(
        "Let ChatGPT search the web: off by default, written per account, the built-in slot's type first"
    )
    func planSearch() async throws {
        let host = FakeHost()
        host.reply(RPC.SettingsSet.self, with: Empty())
        host.reply(
            RPC.KeysStatus.self,
            with: KeyList(keys: [
                KeyStatus(
                    provider: "chatgpt", source: .keychain, account: Self.ada,
                    searchRefused: ["gpt-6-luna", "gpt-6.2-sol"]),
                KeyStatus(
                    provider: "work", source: .keychain,
                    account: Account(state: .expired, label: "ada@work.example")),
                KeyStatus(provider: "anthropic", source: .keychain),
            ]))
        let model = SettingsModel(client: host, env: .testing())
        await model.load()
        #expect(model.accounts.map(\.id) == ["chatgpt", "work"])
        #expect(model.accounts.allSatisfy(model.offersPlanSearch))
        #expect(!model.providers.contains(where: model.offersPlanSearch))
        #expect(!model.planSearch("chatgpt") && !model.planSearch("work"))
        #expect(
            model.planSearchRefused("chatgpt")
                == "ChatGPT plan: web search is not available for gpt-6-luna and gpt-6.2-sol.")
        #expect(model.planSearchRefused("work") == nil)

        await model.setPlanSearch("chatgpt", true)
        #expect(model.planSearch("chatgpt"))
        #expect(
            host.params(of: "settings.set") == [
                ["key": "providers.chatgpt.type", "value": "chatgpt"],
                ["key": "providers.chatgpt.web_search", "value": true],
            ])
        host.clearCalls()
        await model.setPlanSearch("chatgpt", false)
        #expect(!model.planSearch("chatgpt"))
        #expect(
            host.params(of: "settings.set") == [
                ["key": "providers.chatgpt.web_search", "value": false]
            ])
        host.clearCalls()
        // Another account has its type already.
        await model.setPlanSearch("work", true)
        #expect(
            host.params(of: "settings.set") == [
                ["key": "providers.work.web_search", "value": true]
            ])
    }

    @Test("the slot nobody signed in to offers no web search")
    func planSearchBeforeSignIn() async {
        let host = FakeHost()
        host.reply(RPC.KeysStatus.self, with: KeyList(keys: []))
        let model = SettingsModel(client: host, env: .testing())
        await model.load()
        #expect(model.accounts.map(\.id) == ["chatgpt"])
        #expect(!model.accounts.contains(where: model.offersPlanSearch))
    }

    @Test("the models a plan's web search was refused for, as its card lists them")
    func searchRefusedLine() {
        #expect(ProviderWords.searchRefused([]) == nil)
        #expect(
            ProviderWords.searchRefused(["a"])
                == "ChatGPT plan: web search is not available for a.")
        #expect(
            ProviderWords.searchRefused(["a", "b"])
                == "ChatGPT plan: web search is not available for a and b.")
        #expect(
            ProviderWords.searchRefused(["a", "b", "c"])
                == "ChatGPT plan: web search is not available for a, b and c.")
    }
}

/// A value shared with a FakeHost handler.
final class SharedValue<T: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var stored: T
    init(_ value: T) { stored = value }
    var value: T { lock.withLock { stored } }
    func set(_ value: T) { lock.withLock { stored = value } }
}
