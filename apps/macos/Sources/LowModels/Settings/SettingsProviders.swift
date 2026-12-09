import Foundation
import LowClient
import LowProtocol

// Settings › Providers (ui-spec 6.4 and mockups/settings-providers.html): a row per provider
// with where its key comes from, the open row that takes a new key, Ollama when it runs,
// the custom servers, and the default model and effort. Above them, "Use your ChatGPT
// plan": a row per ChatGPT account with who is signed in, and Sign in, Sign out and
// Register again.

extension SettingsModel {
    /// The Providers card, in the mockup's order: the providers that take a key, Ollama when
    /// it answered, then the custom servers.
    public var providers: [SettingsProvider] {
        let custom = Set(customServerIDs)
        var rows = keys.filter { !custom.contains($0.provider) && $0.account == nil }.map {
            status in
            SettingsProvider(
                id: status.provider, name: SettingsProvider.displayName(status.provider),
                kind: .keyed(status.source, variable: status.env))
        }
        if case .reachable(let models, let address) = servers["ollama"] {
            let url = address ?? string("providers.ollama.base_url")
            rows.append(
                SettingsProvider(
                    id: "ollama", name: SettingsProvider.displayName("ollama"),
                    kind: .localServer(
                        address: url.map(Self.hostAndPort) ?? Self.ollamaAddress,
                        models: models.count)))
        }
        for id in custom {
            let address = string("providers.\(id).base_url") ?? ""
            let reachable: Bool? =
                switch servers[id] {
                case .reachable: true
                case .unreachable: false
                case .probing, nil: nil
                }
            rows.append(
                SettingsProvider(
                    id: id, name: id, kind: .customServer(address: address, reachable: reachable)
                ))
        }
        return rows
    }

    /// The "Use your ChatGPT plan" card: the built-in `chatgpt` (not signed in until the
    /// host lists it), then every other ChatGPT account the host lists.
    public var accounts: [SettingsProvider] {
        var rows = keys.compactMap { status -> SettingsProvider? in
            guard let account = status.account else { return nil }
            return SettingsProvider(
                id: status.provider, name: SettingsProvider.displayName(status.provider),
                kind: .account(account, stored: status.source))
        }
        if !rows.contains(where: { $0.id == SignIn.provider }) {
            rows.insert(
                SettingsProvider(
                    id: SignIn.provider, name: SettingsProvider.displayName(SignIn.provider),
                    kind: .account(Account(state: .none), stored: .missing)),
                at: 0)
        }
        return rows
    }

    /// Where Ollama answers unless its provider says otherwise (docs/config.md).
    static let ollamaAddress = "127.0.0.1:11434"

    /// `http://127.0.0.1:11434/v1` as the row shows it: `127.0.0.1:11434`.
    static func hostAndPort(_ url: String) -> String {
        guard let parts = URLComponents(string: url), let host = parts.host else { return url }
        return parts.port.map { "\(host):\($0)" } ?? host
    }

    /// The status line of a provider's row (6.4's table).
    public func statusLine(_ provider: SettingsProvider) -> String {
        let tested = testedToday(provider.id) ? " · last tested today" : ""
        switch provider.kind {
        case .keyed(.keychain, _): return "Key in the keychain" + tested
        case .keyed(.file, _): return "Key in credentials.toml" + tested
        case .keyed(.env, let variable):
            return "Key from \(variable ?? "a variable") in your environment"
        case .keyed(.missing, _): return "No key"
        case .keyed(.unknown, _): return "Key found" + tested
        case .localServer(let address, let models):
            return "\(address) · running · \(models) \(models == 1 ? "model" : "models")"
        case .customServer(let address, let reachable):
            return reachable == false ? "\(address) · not reachable" : address
        case .account(let account, _):
            switch signIns[provider.id] {
            case .waiting: return SignIn.waiting
            case .signingOut: return "Signing out"
            case .unconfirmed:
                return "Signed out on this computer. OpenAI did not confirm it; you can "
                    + "disconnect LOW in ChatGPT settings."
            case .failed, nil: return SignIn.status(account)
            }
        }
    }

    // MARK: Accounts

    /// The account row's sign-in error, in the host's words.
    public func signInError(_ provider: String) -> String? {
        if case .failed(let message) = signIns[provider] { return message }
        return nil
    }

    /// A sign-in or sign-out of this account is under way.
    public func isSigningIn(_ provider: String) -> Bool {
        switch signIns[provider] {
        case .waiting, .signingOut: true
        default: false
        }
    }

    /// "Continue with ChatGPT": start a `sign_in` job; its page opens in the browser once
    /// the host gives it. "Enable ChatGPT plan usage" passes `consent`, "Register again"
    /// `fresh`.
    public func signIn(_ provider: String, consent: Bool = false, fresh: Bool = false) async {
        guard !isSigningIn(provider) else { return }
        signIns[provider] = .waiting(nil, page: nil)
        do {
            try await start(
                .signIn(provider: provider, consent: consent, fresh: fresh), for: .signIn(provider))
        } catch {
            signIns[provider] = .failed(Self.message(error))
        }
    }

    /// "Cancel" while the browser is open: the host closes its listener.
    public func cancelSignIn(_ provider: String) async {
        guard case .waiting(let id?, _) = signIns[provider] else { return }
        do {
            try await client.cancelJob(id)
        } catch {
            signIns[provider] = .failed(Self.message(error))
        }
    }

    /// "Got it" on the first-time dialog.
    public func dismissWelcome() {
        welcome = nil
    }

    /// "Add another ChatGPT account": open the row that takes its name.
    public func addAccount() {
        accountDraft = SettingsAccountDraft()
    }

    public func cancelAccount() {
        accountDraft = nil
    }

    /// Provider ids that a new account cannot take: the built-in ones and `[providers]`.
    public var takenProviderIDs: Set<String> {
        let configured = value("providers")?.objectValue ?? [:]
        return Set([
            "anthropic", "openai", "openrouter", "venice", "ollama", "local", SignIn.provider,
        ])
            .union(configured.keys)
    }

    /// Save the new account as `[providers.<name>] type = "chatgpt"` (`settings.set`), then
    /// sign in to it. It is used only for the models chosen under it: LOW never moves
    /// requests from one account to another.
    public func saveAccount() async {
        guard var draft = accountDraft else { return }
        let name = draft.name.trimmingCharacters(in: .whitespaces)
        if let problem = SignIn.checkName(name, taken: takenProviderIDs) {
            draft.error = problem
            accountDraft = draft
            return
        }
        draft.isSaving = true
        draft.error = nil
        accountDraft = draft
        do {
            try await client.setSetting("providers.\(name).type", .string(SignIn.provider))
        } catch {
            draft.isSaving = false
            draft.error = Self.message(error)
            accountDraft = draft
            return
        }
        accountDraft = nil
        config = SettingsJSON.setting(config, "providers.\(name).type", .string(SignIn.provider))
        await refreshKeys()
        await signIn(name)
    }

    /// "Open the page again", in case the browser window was closed.
    public func reopenSignInPage(_ provider: String) {
        if case .waiting(_, let page?) = signIns[provider] { env.urls.open(page) }
    }

    /// "Sign out": the host revokes the tokens, then forgets them; the registration stays.
    public func signOut(_ provider: String) async {
        guard !isSigningIn(provider) else { return }
        signIns[provider] = .signingOut
        do {
            try await start(.signOut(provider: provider), for: .signOut(provider))
        } catch {
            signIns[provider] = .failed(Self.message(error))
        }
    }

    func followSignIn(_ job: Job, _ provider: String) {
        switch job.state {
        case .queued, .running, .unknown:
            let page = SignIn.page(job.openUrl)
            if let page, !openedPages.contains(job.id) {
                openedPages.insert(job.id)
                env.urls.open(page)
            }
            var known: URL?
            if case .waiting(_, let before) = signIns[provider] { known = before }
            signIns[provider] = .waiting(job.id, page: page ?? known)
        case .done:
            if case .signIn(let result) = job.result, !SignIn.isReady(result.account),
                result.account.state == .signedIn
            {
                signIns[provider] = .failed(SignIn.planUseOff(result.account))
            } else {
                signIns[provider] = nil
            }
            if case .signIn(let result) = job.result,
                SignIn.welcomeOnce(result, defaults: env.defaults)
            {
                welcome = provider
            }
            refreshKeysLater()
        case .failed:
            signIns[provider] = .failed(job.message ?? job.title)
        case .cancelled:
            signIns[provider] = nil
        }
    }

    /// Read `keys.status` again after an account changed; `settle()` waits for it.
    private func refreshKeysLater() {
        let before = accountRefresh
        accountRefresh = Task { [weak self] in
            await before?.value
            await self?.refreshKeys()
        }
    }

    /// Wait until the account rows read after a sign-in or sign-out have come.
    public func settle() async {
        while let task = accountRefresh {
            await task.value
            if accountRefresh == task { accountRefresh = nil }
        }
    }

    func followSignOut(_ job: Job, _ provider: String) {
        switch job.state {
        case .queued, .running, .unknown:
            signIns[provider] = .signingOut
        case .done:
            if case .signOut(let result) = job.result, !result.revoked {
                signIns[provider] = .unconfirmed
            } else {
                signIns[provider] = nil
            }
            refreshKeysLater()
        case .failed, .cancelled:
            signIns[provider] = .failed(job.message ?? job.title)
        }
    }

    // MARK: Keys

    /// Open a provider's row for a new key ("Add key", "Replace").
    public func editKey(_ provider: String) {
        editingKey = provider
        keyDraft = ""
        keyError = nil
    }

    /// "Cancel": close the row; the typed key is dropped.
    public func cancelKey() {
        editingKey = nil
        keyDraft = ""
        keyError = nil
    }

    /// "Save and test": store the typed key (`keys.set`), then check it (`validate_key`
    /// without the key, so the key goes to the host once). The row stays open while the
    /// check runs and closes when the key works.
    public func saveAndTestKey() async {
        guard let provider = editingKey else { return }
        let key = keyDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !key.isEmpty else { return }
        keyError = nil
        do {
            try await client.setKey(provider: provider, key: key)
        } catch {
            keyError = Self.message(error)
            return
        }
        await refreshKeys()
        await testKey(provider)
    }

    /// "Test": check the key the host finds for a provider.
    public func testKey(_ provider: String) async {
        keyTests[provider] = .testing
        do {
            try await start(.validateKey(provider: provider), for: .keyTest(provider))
        } catch {
            keyTests[provider] = .failed(message: Self.message(error))
        }
    }

    /// "Remove": take the key out of the keychain and credentials.toml.
    public func removeKey(_ provider: String) async {
        writeError = nil
        do {
            try await client.removeKey(provider: provider)
            keyTests[provider] = nil
        } catch {
            writeError = Self.message(error)
        }
        await refreshKeys()
    }

    func refreshKeys() async {
        do {
            keys = try await client.keyStatus()
            refreshSearch()
        } catch {
            writeError = Self.message(error)
        }
    }

    /// The key was checked today and works.
    public func testedToday(_ provider: String) -> Bool {
        guard case .done(.works, _, let at) = keyTests[provider] else { return false }
        return Calendar.current.isDate(at, inSameDayAs: env.clock.now())
    }

    func followKeyTest(_ job: Job, _ provider: String) {
        switch job.state {
        case .done:
            guard case .validateKey(let result) = job.result else {
                keyTests[provider] = .failed(message: job.message)
                return
            }
            keyTests[provider] = .done(
                check: result.check, message: job.message, at: env.clock.now())
            if !result.models.isEmpty { cloudModels[provider] = result.models }
            if result.check == .works, editingKey == provider { cancelKey() }
        case .failed, .cancelled:
            keyTests[provider] = .failed(message: job.message)
        default:
            keyTests[provider] = .testing
        }
    }

    // MARK: Servers

    /// Ask Ollama and the custom servers for their models, once per window: the Providers
    /// page calls it when it first shows.
    public func probe() async {
        guard !probed else { return }
        probed = true
        for id in ["ollama"] + customServerIDs {
            await listModels(id)
        }
    }

    /// Ask a server for its models: "Refresh", "Retry".
    public func listModels(_ provider: String) async {
        servers[provider] = .probing
        do {
            try await start(.listModels(provider: provider), for: .serverList(provider))
        } catch {
            servers[provider] = .unreachable(message: Self.message(error))
        }
    }

    func followServerList(_ job: Job, _ provider: String) {
        switch job.state {
        case .done:
            if case .listModels(let list) = job.result {
                servers[provider] = .reachable(
                    models: list.models.map(\.id), address: list.baseUrl)
            } else {
                servers[provider] = .unreachable(message: job.message)
            }
        case .failed, .cancelled:
            servers[provider] = .unreachable(message: job.message)
        default:
            servers[provider] = .probing
        }
        refreshSearch()
    }

    /// The servers in `[providers]` that are not built in.
    public var customServerIDs: [String] {
        let configured = value("providers")?.objectValue ?? [:]
        return configured.keys.sorted().filter { id in
            let type = configured[id]?["type"]?.stringValue
            return type == "openai-compatible" || type == "llama-server"
        }
    }

    /// "Add an OpenAI-compatible server": open an empty row.
    public func addServer() {
        serverDraft = SettingsServerDraft()
    }

    /// "Edit": open a custom server's row with its address.
    public func editServer(_ id: String) {
        serverDraft = SettingsServerDraft(
            name: id, address: string("providers.\(id).base_url") ?? "", isNew: false)
    }

    public func cancelServer() {
        serverDraft = nil
    }

    /// "Remove" on a custom server: its `[providers.<id>]` table leaves config.toml
    /// (`settings.unset`), and its key, when it has one stored, goes too.
    public func removeServer(_ id: String) async {
        writeError = nil
        do {
            try await client.unsetSetting("providers.\(id)")
        } catch {
            writeError = Self.message(error)
            return
        }
        if keys.contains(where: { $0.provider == id && [.keychain, .file].contains($0.source) }) {
            try? await client.removeKey(provider: id)
        }
        if serverDraft?.name == id { serverDraft = nil }
        servers[id] = nil
        if let fresh = try? await client.settings() {
            settings = fresh
            config = SettingsJSON.setting(
                config, "providers", fresh.value("providers") ?? .object([:]))
        }
        await refreshKeys()
        hooks.changed?("providers")
    }

    /// Save the open server row: `type` first, then `base_url` (the file must parse after
    /// each write), then the key when one was typed; then ask the server for its models.
    public func saveServer() async {
        guard var draft = serverDraft else { return }
        let name = draft.name.trimmingCharacters(in: .whitespaces)
        let address = draft.address.trimmingCharacters(in: .whitespaces)
        guard !name.isEmpty, !address.isEmpty else { return }
        draft.isSaving = true
        draft.error = nil
        serverDraft = draft
        do {
            if draft.isNew {
                try await client.setSetting("providers.\(name).type", "openai-compatible")
            }
            try await client.setSetting("providers.\(name).base_url", .string(address))
            let key = draft.key.trimmingCharacters(in: .whitespacesAndNewlines)
            if !key.isEmpty { try await client.setKey(provider: name, key: key) }
        } catch {
            draft.isSaving = false
            draft.key = ""
            draft.error = Self.message(error)
            serverDraft = draft
            return
        }
        serverDraft = nil
        if let fresh = try? await client.settings() {
            settings = fresh
            config = SettingsJSON.setting(
                config, "providers", fresh.value("providers") ?? .object([:]))
        }
        await refreshKeys()
        await listModels(name)
    }

    // MARK: Defaults

    /// The "Default model" picker's choices, grouped as the model picker groups them (5.17):
    /// the local models in config.toml, the models key checks listed, and those of the
    /// servers. The current default comes first when no group has it.
    public var modelChoices: [SettingsModelChoice] {
        var choices: [SettingsModelChoice] = []
        func add(_ model: String, _ group: SettingsModelChoice.Group) {
            if !choices.contains(where: { $0.model == model }) {
                choices.append(SettingsModelChoice(model, group))
            }
        }
        if case .array(let models) = value("local.models") {
            for case .string(let id)? in models.map({ $0["id"] }) { add("local/\(id)", .local) }
        }
        for provider in cloudModels.keys.sorted() {
            for model in cloudModels[provider] ?? [] { add("\(provider)/\(model)", .cloud) }
        }
        for provider in servers.keys.sorted() {
            guard case .reachable(let models, _) = servers[provider] else { continue }
            for model in models { add("\(provider)/\(model)", .servers) }
        }
        if let current = string("default_model"), !choices.contains(where: { $0.model == current })
        {
            let group: SettingsModelChoice.Group =
                current.hasPrefix("local/") ? .local : .cloud
            choices.insert(SettingsModelChoice(current, group), at: 0)
        }
        return choices
    }
}

// MARK: The providers page of plan-frontier 5.4 (F4-14)

/// What a provider's card says on its state line, by its dot's colour.
public enum ProviderState: Hashable, Sendable {
    /// A key that worked when last tested: `success`.
    case connected
    /// A key that has not been tested, or a server not asked yet: `text_muted`.
    case untested
    /// A key whose last test failed, or a server that does not answer: `error`.
    case failing
    /// No key: `text_disabled`.
    case off
}

/// One of "Add a provider"'s tiles: what it adds, and how it is opened.
public struct ProviderTile: Hashable, Sendable, Identifiable {
    public enum Action: Hashable, Sendable {
        /// Another ChatGPT account.
        case account
        /// A key for a built-in provider.
        case key(String)
        /// An OpenAI-compatible server of the user's own.
        case server
    }

    public var title: String
    public var action: Action
    public var id: String { title }
}

/// Words of the providers page (plan-frontier 5.4), the Swift twin of
/// `low_view::app::settings::checked_words`.
public enum ProviderWords {
    /// "Add a provider", the row of tiles.
    public static let addProvider = "Add a provider"
    public static let models = "Models"
    public static let usageThisMonth = "Usage this month"
    public static let replaceKey = "Replace key"
    public static let remove = "Remove\u{2026}"

    /// The tiles, in the wireframe's order.
    public static let tiles: [ProviderTile] = [
        ProviderTile(title: "ChatGPT plan", action: .account),
        ProviderTile(title: "Anthropic key", action: .key("anthropic")),
        ProviderTile(title: "OpenAI key", action: .key("openai")),
        ProviderTile(title: "OpenRouter", action: .key("openrouter")),
        ProviderTile(title: "Venice", action: .key("venice")),
        ProviderTile(title: "A server I run", action: .server),
    ]

    /// A provider's last key test: "tested today, 420 ms", "tested 3 days ago", "the last
    /// test failed yesterday".
    public static func checked(_ c: KeyChecked, nowMs: Int) -> String {
        let days = max(0, nowMs - c.atMs) / 86_400_000
        let when =
            switch days {
            case 0: "today"
            case 1: "yesterday"
            default: "\(days) days ago"
            }
        guard c.ok else { return "the last test failed \(when)" }
        return c.latencyMs.map { "tested \(when), \($0) ms" } ?? "tested \(when)"
    }

    /// A ChatGPT plan account's toggle (`providers.<id>.web_search`), and its note.
    public static let planSearch = "Let ChatGPT search the web"
    public static let planSearchNote = "Uses ChatGPT's own web search. Off by default."

    /// What a plan's card says when models refused its web search: "ChatGPT plan: web
    /// search is not available for gpt-6-luna." ("a and b", "a, b and c"); nil when none did
    /// (`low_view::app::settings::search_refused_line`).
    public static func searchRefused(_ models: [String]) -> String? {
        guard let last = models.last else { return nil }
        let list =
            models.count == 1 ? last : "\(models.dropLast().joined(separator: ", ")) and \(last)"
        return "ChatGPT plan: web search is not available for \(list)."
    }

    /// The provider's monogram: its name's first letter.
    public static func monogram(_ name: String) -> String {
        name.first.map { String($0).uppercased() } ?? "?"
    }
}

extension SettingsModel {
    /// A provider's state line (F4-14): the dot and the words, as the egui card says them:
    /// "Connected · tested today, 420 ms", "Not working · the last test failed yesterday",
    /// "Never tested", "No key"; from its last key test (`KeyStatus.checked`, or one run in
    /// this window).
    public func stateLine(_ provider: SettingsProvider) -> (state: ProviderState, text: String) {
        let nowMs = Int(env.clock.now().timeIntervalSince1970 * 1000)
        switch provider.kind {
        case .keyed(.missing, _):
            return (.off, "No key")
        case .keyed:
            if case .done(let check, _, let at) = keyTests[provider.id] {
                let words = ProviderWords.checked(
                    KeyChecked(atMs: Int(at.timeIntervalSince1970 * 1000), ok: check == .works),
                    nowMs: nowMs)
                return check == .works
                    ? (.connected, "Connected \u{00b7} \(words)")
                    : (.failing, "Not working \u{00b7} \(words)")
            }
            if case .failed = keyTests[provider.id] {
                return (.failing, "Not working \u{00b7} the test failed")
            }
            guard let c = keys.first(where: { $0.provider == provider.id })?.checked else {
                return (.untested, "Never tested")
            }
            let words = ProviderWords.checked(c, nowMs: nowMs)
            return c.ok
                ? (.connected, "Connected \u{00b7} \(words)")
                : (.failing, "Not working \u{00b7} \(words)")
        case .localServer:
            return (.connected, "Running")
        case .customServer(_, let reachable):
            return reachable == false
                ? (.failing, "Not reachable")
                : reachable == true ? (.connected, "Answering") : (.untested, "Not asked yet")
        case .account:
            return (.untested, statusLine(provider))
        }
    }

    /// A provider's facts under its name: where its key comes from, and how many models it
    /// lists: "Key in the keychain · 14 models".
    public func factsLine(_ provider: SettingsProvider) -> String {
        var parts = [
            statusLine(provider).replacingOccurrences(of: " · last tested today", with: "")
        ]
        let n = providerModels(provider.id).count
        if n > 0, case .keyed = provider.kind { parts.append(n == 1 ? "1 model" : "\(n) models") }
        return parts.joined(separator: " \u{00b7} ")
    }

    /// The models a provider lists in the pickers, and those its `hide` keeps out (F4-14):
    /// a model and whether it is shown.
    public func providerModels(_ provider: String) -> [(model: String, shown: Bool)] {
        let listed = modelList.rows.filter { $0.provider == provider }.map { row in
            row.id.split(separator: "/", maxSplits: 1).last.map(String.init) ?? row.id
        }
        let hidden = list("providers.\(provider).hide")
        var out = listed.map { ($0, !hidden.contains($0)) }
        for model in hidden where !listed.contains(model) { out.append((model, false)) }
        return out
    }

    /// "Models": a model shown in the pickers, or kept out (`providers.<id>.hide`).
    public func toggleModel(_ model: String, of provider: String) async {
        var hidden = list("providers.\(provider).hide")
        if let i = hidden.firstIndex(of: model) {
            hidden.remove(at: i)
        } else {
            hidden.append(model)
        }
        await set(
            "providers.\(provider).hide",
            hidden.isEmpty ? .null : .array(hidden.map { .string($0) }))
        modelList.refresh()
    }

    // MARK: The plan's web search

    /// Whether an account's row offers "Let ChatGPT search the web": a ChatGPT plan account
    /// someone registered (signed in, signed out or expired), not the slot nobody signed in
    /// to yet.
    public func offersPlanSearch(_ provider: SettingsProvider) -> Bool {
        guard case .account(let account, _) = provider.kind else { return false }
        return account.state != .none
    }

    /// Whether a ChatGPT plan account lets ChatGPT search the web
    /// (`providers.<id>.web_search`, off by default).
    public func planSearch(_ provider: String) -> Bool {
        bool("providers.\(provider).web_search")
    }

    /// "Let ChatGPT search the web": `providers.<id>.web_search`. The built-in slot has no
    /// table until something is set in it, so its `type` goes first, since a table without
    /// one does not load.
    public func setPlanSearch(_ provider: String, _ on: Bool) async {
        let kind = "providers.\(provider).type"
        if provider == SignIn.provider, string(kind) == nil {
            await set(kind, .string(SignIn.provider))
        }
        await set("providers.\(provider).web_search", .bool(on))
    }

    /// What an account's card says of the models whose plan refused web search, if any did.
    public func planSearchRefused(_ provider: String) -> String? {
        ProviderWords.searchRefused(
            keys.first { $0.provider == provider }?.searchRefused ?? [])
    }

    /// One of "Add a provider"'s tiles.
    public func add(_ tile: ProviderTile) {
        switch tile.action {
        case .account: addAccount()
        case .key(let id): editKey(id)
        case .server: addServer()
        }
    }

    /// The tiles still to offer: a key's tile goes once its provider has a key.
    public var providerTiles: [ProviderTile] {
        ProviderWords.tiles
    }
}
