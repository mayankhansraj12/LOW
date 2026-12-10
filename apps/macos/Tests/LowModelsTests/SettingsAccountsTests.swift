import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// Settings › Providers, "Use your ChatGPT plan", played from `auth_chatgpt.jsonl`: the
/// account row says who is signed in and where the tokens are kept, never a token; Sign
/// in opens the job's page once and Cancel stops it; a declined consent shows the host's
/// words; Sign out leaves the account signed out.
@MainActor
@Suite("Settings: ChatGPT accounts")
struct SettingsAccountsTests {
    static let firstPage = "http://127.0.0.1:49152/auth/start?a=Zk3vQ0pXr1cT9w"
    static let secondPage = "http://127.0.0.1:49153/auth/start?a=Qm8sLx2nVd0aYe"

    /// A FakeHost playing auth_chatgpt.jsonl, and a loaded Settings model on it (the
    /// fixture records `keys.status` only; the rest of the window has nothing to show).
    private func playing() async throws -> (FakeHost, SettingsModel, RecordingURLOpener) {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("auth_chatgpt"), on: host)
        let urls = RecordingURLOpener()
        var env = AppEnvironment.testing()
        env.urls = urls
        let model = SettingsModel(client: host, env: env)
        host.start { events in
            for event in events { model.apply(event) }
        }
        await model.load()
        return (host, model, urls)
    }

    private func account(_ model: SettingsModel) throws -> (Account, KeySource) {
        let row = try #require(model.accounts.first)
        guard case .account(let account, let stored) = row.kind else {
            Issue.record("not an account row: \(row)")
            throw CancellationError()
        }
        return (account, stored)
    }

    @Test("sign in, cancel, sign in again, a declined consent, then sign out")
    func signInAndOut() async throws {
        let (host, model, urls) = try await playing()
        // Nobody has signed in: the built-in row is there anyway, and the key rows do not
        // include it.
        #expect(model.accounts.map(\.id) == ["chatgpt"])
        #expect(model.accounts.map(\.name) == ["ChatGPT"])
        #expect(model.providers.map(\.name) == ["Anthropic", "OpenAI", "OpenRouter", "Venice"])
        let none = try #require(model.accounts.first)
        #expect(model.statusLine(none) == "Not signed in")

        await model.signIn("chatgpt")
        await host.settle()
        #expect(urls.opened.map(\.absoluteString) == [Self.firstPage])
        #expect(model.statusLine(none) == SignIn.waiting)
        #expect(model.isSigningIn("chatgpt"))
        model.reopenSignInPage("chatgpt")
        #expect(urls.opened.count == 2)
        await model.cancelSignIn("chatgpt")
        await host.settle()
        #expect(host.params(of: "jobs.cancel") == [["job": 1]])
        #expect(model.signIns["chatgpt"] == nil)
        #expect(model.signInError("chatgpt") == nil)

        await model.signIn("chatgpt")
        await host.settle()
        await model.settle()
        #expect(urls.opened.last?.absoluteString == Self.secondPage)
        #expect(model.signIns["chatgpt"] == nil)
        let (signedIn, stored) = try account(model)
        #expect(signedIn.state == .signedIn && signedIn.planUsage)
        #expect(stored == .keychain)
        let row = try #require(model.accounts.first)
        #expect(model.statusLine(row) == "Signed in as ada@example.com")
        #expect(model.providers.map(\.id).contains("chatgpt") == false)

        await model.signIn("chatgpt", consent: true)
        await host.settle()
        #expect(
            model.signInError("chatgpt")
                == "You declined to connect LOW to your ChatGPT plan. Nothing was changed.")
        #expect(try account(model).0.state == .signedIn, "nothing was changed")

        await model.signOut("chatgpt")
        await host.settle()
        await model.settle()
        let (signedOut, gone) = try account(model)
        #expect(signedOut.state == .signedOut)
        #expect(gone == .missing)
        #expect(
            model.statusLine(try #require(model.accounts.first)) == "Signed out of ada@example.com")
        #expect(
            host.params(of: "jobs.start").compactMap { $0["spec"] } == [
                ["kind": "sign_in", "provider": "chatgpt"],
                ["kind": "sign_in", "provider": "chatgpt"],
                ["kind": "sign_in", "provider": "chatgpt", "consent": true],
                ["kind": "sign_out", "provider": "chatgpt"],
            ])
        // No key is ever stored or removed for it.
        #expect(host.params(of: "keys.set").isEmpty && host.params(of: "keys.remove").isEmpty)
    }

    @Test("each state of an account row says what it is; Register again signs in afresh")
    func states() async throws {
        let host = FakeHost()
        let accounts: [KeyStatus] = [
            KeyStatus(
                provider: "chatgpt", source: .keychain,
                account: Account(state: .expired, label: "ada@example.com")),
            KeyStatus(
                provider: "chatgpt-work", source: .file,
                account: Account(
                    state: .signedIn, label: "ada@work.example (chatgpt-work)",
                    email: "ada@work.example", planUsage: false)),
        ]
        host.reply(RPC.KeysStatus.self, with: KeyList(keys: accounts))
        let jobs = JobCounter()
        host.on(RPC.JobsStart.self) { start in
            JobStarted(
                job: Job(
                    id: JobID(jobs.next()), spec: start.spec, title: "", state: .running,
                    started: 0, updated: 0))
        }
        let model = SettingsModel(client: host, env: .testing())
        host.start { events in
            for event in events { model.apply(event) }
        }
        await model.load()
        #expect(model.accounts.map(\.id) == ["chatgpt", "chatgpt-work"])
        #expect(
            model.accounts.map(model.statusLine) == [
                "Sign-in expired for ada@example.com",
                "Signed in as ada@work.example (chatgpt-work), but ChatGPT plan use isn't "
                    + "enabled for LOW. Enable it, or use an API key.",
            ])
        await model.signIn("chatgpt", fresh: true)
        #expect(
            host.params(of: "jobs.start").compactMap { $0["spec"] } == [
                ["kind": "sign_in", "provider": "chatgpt", "fresh": true]
            ])
        // One sign-in per account at a time.
        await model.signIn("chatgpt")
        #expect(host.params(of: "jobs.start").count == 1)
        // A sign-out the provider did not confirm says so.
        await model.signOut("chatgpt-work")
        let work = try #require(model.accounts.last)
        host.emit(
            .job(
                Job(
                    id: JobID(2), spec: .signOut(provider: "chatgpt-work"), title: "",
                    state: .done, message: "Signed out",
                    result: .signOut(
                        SignOutResult(
                            provider: "chatgpt-work", revoked: false,
                            account: Account(state: .signedOut))),
                    started: 0, updated: 1)))
        await host.settle()
        await model.settle()
        #expect(model.statusLine(work).hasPrefix("Signed out on this computer."))
    }
}
