import LowModels
import LowProtocol
import SwiftUI

/// Settings › Providers (6.4; plan-frontier 5.4, F4-14): "Use your ChatGPT plan" with a row
/// per ChatGPT account, then one card a provider (a monogram tile, a state line from its
/// last key test, its facts and actions, "Models" with a toggle a model), "Add a provider"
/// as a row of tiles, the defaults, and where they are saved. Tests run only on a click;
/// nothing polls.
struct ProvidersPage: View {
    @Bindable var model: SettingsModel
    @Environment(\.look) private var look

    /// The line under the defaults, and its button.
    static let savedNote = "Saved to config.toml in place; your comments are kept."
    static let addServer = "Add an OpenAI-compatible server"
    static let defaults = "Defaults"
    static let openConfig = "Open config.toml"

    /// A provider card's controls, as the card shows them when it is not being edited:
    /// each a button, "Models" a menu button.
    static func controls(_ provider: SettingsProvider) -> [(role: String, name: String)] {
        let models = ("menu-button", ProviderWords.models)
        switch provider.kind {
        case .keyed(.missing, _): return [("button", "Add key")]
        case .keyed(.env, _): return [("button", "Test"), models]
        case .keyed:
            return [
                ("button", "Test"), ("button", ProviderWords.replaceKey), models,
                ("button", ProviderWords.usageThisMonth), ("button", ProviderWords.remove),
            ]
        case .localServer: return [("button", "Refresh")]
        case .customServer: return [("button", "Edit"), ("button", "Retry"), ("button", "Remove")]
        case .account: return []
        }
    }

    /// The names of a provider card's controls.
    static func buttons(_ provider: SettingsProvider) -> [String] {
        controls(provider).map(\.name)
    }

    /// The buttons of a ChatGPT account's row, as `AccountRow` shows them.
    @MainActor static func accountButtons(_ model: SettingsModel, _ provider: SettingsProvider)
        -> [String]
    {
        let id = provider.id
        if case .waiting = model.signIns[id] { return [SignIn.openAgain, "Cancel"] }
        var account: Account?
        if case .account(let a, _) = provider.kind { account = a }
        var out: [String] = []
        switch account?.state {
        case .signedIn?:
            if !SignIn.isReady(account) { out.append(SignIn.enablePlanUse) }
            out.append(SignIn.signOut)
        default:
            out.append(SignIn.button)
        }
        if account?.state != SignInState.none || model.signInError(id) != nil {
            out.append(SignIn.registerAgain)
        }
        return out
    }

    /// The page between its heading and the defaults, as assistive technology reads it
    /// (`outline-settings-providers.txt`): the ChatGPT plan card, a group per provider with
    /// its controls, then "Add a provider" and its tiles.
    @MainActor static func outline(_ model: SettingsModel) -> [ParityOutline.Line] {
        typealias Line = ParityOutline.Line
        var out = [Line(depth: 0, role: "group", name: A11y.useYourChatGPTPlan)]
        for account in model.accounts {
            for label in accountButtons(model, account) {
                out.append(Line(depth: 1, role: "button", name: label))
            }
            if model.offersPlanSearch(account) {
                out.append(Line(depth: 1, role: "toggle", name: ProviderWords.planSearch))
            }
        }
        for provider in model.providers {
            out.append(Line(depth: 0, role: "group", name: provider.name))
            for c in controls(provider) {
                out.append(Line(depth: 1, role: c.role, name: c.name))
            }
        }
        out.append(Line(depth: 0, role: "group", name: ProviderWords.addProvider))
        for tile in model.providerTiles {
            out.append(Line(depth: 1, role: "button", name: tile.title))
        }
        return out
    }

    var body: some View {
        AccountsCard(model: model)
        ForEach(model.providers) { provider in
            ProviderCard(model: model, provider: provider)
        }
        if model.accountDraft != nil { AccountForm(model: model) }
        if model.serverDraft != nil { ServerForm(model: model) }
        if let id = model.editingKey, !model.providers.contains(where: { $0.id == id }) {
            // A key for a provider that has no card yet, from its tile.
            Card(padded: true) { KeyEditor(model: model, provider: id) }
        }
        AddProviderTiles(model: model)
        SettingsGroupTitle(ProvidersPage.defaults)
        Card {
            DefaultModelRow(model: model)
            CardDivider()
            CatalogRow(model, "default_effort")
        }
        SettingsGroupTitle(SettingsCatalog.whereKeys)
        Card {
            SecretStoreRow(model: model)
                .disabled(model.keychainOff, reason: SettingsModel.keychainOffText)
        }
        if model.keychainOff {
            SettingsNote(SettingsModel.keychainOffText)
        } else if let note = SettingApplies.note(
            SettingsCatalog.rows(in: .providers).filter {
                $0.group == SettingsCatalog.whereKeys
            })
        {
            SettingsNote(note)
        }
        HStack(spacing: Tokens.Space.sp16) {
            Text(ProvidersPage.savedNote)
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
            Spacer(minLength: 0)
            if let config = model.files.first {
                LowButton(ProvidersPage.openConfig, variant: .ghost, icon: .external) {
                    model.open(config)
                }
            }
        }
        .task { await model.probe() }
        .task { if !model.modelList.isLoaded { await model.modelList.load() } }
    }
}

/// A provider's card (plan-frontier 5.4): a 32 pt monogram tile (one letter, no third-party
/// logo), the name in `ui_medium` and the state line with its dot at the right; the facts
/// in `small` `text_muted`; then the actions, "Remove…" at the far right. "Add key" and
/// "Replace key" open the card for a new key.
private struct ProviderCard: View {
    let model: SettingsModel
    let provider: SettingsProvider
    @Environment(\.look) private var look

    var body: some View {
        let editing = model.editingKey == provider.id
        let state = model.stateLine(provider)
        Card(padded: true) {
            HStack(alignment: .top, spacing: Tokens.Space.sp12) {
                Monogram(name: provider.name)
                VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                    HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp8) {
                        Text(provider.name)
                            .lowFont(.uiMedium)
                            .foregroundStyle(look.color(.text))
                        if case .customServer = provider.kind {
                            Chip("OpenAI-compatible", variant: .quiet)
                        }
                        Spacer(minLength: Tokens.Space.sp8)
                        HStack(spacing: Tokens.Space.sp6) {
                            LowGlyph(.dot).foregroundStyle(look.color(dot(state.state)))
                            Text(state.text)
                                .lowFont(.small, tabular: true)
                                .foregroundStyle(
                                    look.color(state.state == .failing ? .error : .textMuted)
                                )
                                .lineLimit(1)
                        }
                        .accessibilityElement(children: .combine)
                    }
                    Text(model.factsLine(provider))
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                        .fixedSize(horizontal: false, vertical: true)
                    if editing {
                        KeyEditor(model: model, provider: provider.id)
                    } else {
                        KeyTestView(test: model.keyTests[provider.id])
                        actions
                    }
                }
            }
        }
        .settingsHighlight(model.isHighlighted("provider.\(provider.id)"))
        .id("provider.\(provider.id)")
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(A11y.provider(provider.name)))
    }

    private func dot(_ state: ProviderState) -> ColorRole {
        switch state {
        case .connected: .success
        case .untested: .textMuted
        case .failing: .error
        case .off: .textDisabled
        }
    }

    @ViewBuilder private var actions: some View {
        HStack(spacing: Tokens.Space.sp8) {
            switch provider.kind {
            case .keyed(.missing, _):
                LowButton("Add key", variant: .primary, size: .small) {
                    model.editKey(provider.id)
                }
            case .keyed(.env, _):
                test
                modelsMenu
            case .keyed:
                test
                LowButton(ProviderWords.replaceKey, size: .small) { model.editKey(provider.id) }
                modelsMenu
                LowButton(ProviderWords.usageThisMonth, variant: .ghost, size: .small) {
                    model.hooks.openUsage?(provider.id)
                }
                .disabled(model.hooks.openUsage == nil)
                Spacer(minLength: Tokens.Space.sp8)
                LowButton(ProviderWords.remove, variant: .danger, size: .small) {
                    Task { await model.removeKey(provider.id) }
                }
            case .localServer:
                LowButton("Refresh", size: .small) {
                    Task { await model.listModels(provider.id) }
                }
            case .customServer:
                LowButton("Edit", size: .small) { model.editServer(provider.id) }
                LowButton("Retry", size: .small) {
                    Task { await model.listModels(provider.id) }
                }
                Spacer(minLength: Tokens.Space.sp8)
                LowButton("Remove", variant: .danger, size: .small) {
                    Task { await model.removeServer(provider.id) }
                }
            case .account:
                EmptyView()
            }
        }
    }

    private var test: some View {
        LowButton("Test", size: .small, isLoading: model.keyTests[provider.id] == .testing) {
            Task { await model.testKey(provider.id) }
        }
    }

    /// "Models": the provider's models with a toggle each, shown in the pickers or not.
    private var modelsMenu: some View {
        let models = model.providerModels(provider.id)
        let entries: [MenuEntry] =
            models.isEmpty
            ? [.note("Test the key to list its models")]
            : models.map { m in
                .item(
                    MenuItem(m.model, isCurrent: m.shown, id: m.model) {
                        Task { await model.toggleModel(m.model, of: provider.id) }
                    })
            }
        return LowPicker(
            ProviderWords.models, name: ProviderWords.models, kind: .inline, menu: entries)
    }
}

/// A provider's monogram: one letter in `text_strong` on `control`, 32 pt, radius `r.md`.
private struct Monogram: View {
    let name: String
    @Environment(\.look) private var look

    var body: some View {
        let side = look.scaled(32)
        Text(ProviderWords.monogram(name))
            .lowFont(.uiStrong)
            .foregroundStyle(look.color(.textStrong))
            .frame(width: side, height: side)
            .background(
                RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
                    .fill(look.color(.control))
            )
            .accessibilityHidden(true)
    }
}

/// "Add a provider" (F4-14): a row of tiles, each opening what it adds: another ChatGPT
/// account, a key, or a server of the user's own.
private struct AddProviderTiles: View {
    let model: SettingsModel
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            Text(ProviderWords.addProvider)
                .lowFont(.smallStrong)
                .foregroundStyle(look.color(.textMuted))
                .accessibilityHidden(true)
            FlowLayout(spacing: Tokens.Space.sp8, lineSpacing: Tokens.Space.sp8) {
                ForEach(model.providerTiles) { tile in
                    LowButton(tile.title, variant: .secondary, icon: .plus) { model.add(tile) }
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(ProviderWords.addProvider))
    }
}

/// "Use your ChatGPT plan" (OpenAI's UI guidelines, plan 3.7): the card's title and body,
/// then a row per ChatGPT account.
private struct AccountsCard: View {
    let model: SettingsModel
    @Environment(\.look) private var look

    var body: some View {
        Card {
            VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
                Text(SignIn.cardTitle).lowFont(.uiMedium).foregroundStyle(look.color(.text))
                Text(SignIn.cardBody)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.vertical, Tokens.Space.sp8)
            .padding(.horizontal, Tokens.Space.sp12)
            ForEach(model.accounts) { provider in
                CardDivider()
                AccountRow(model: model, provider: provider)
                if model.offersPlanSearch(provider) {
                    PlanSearchRow(model: model, provider: provider.id)
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(A11y.useYourChatGPTPlan))
        .chatGPTWelcome(isShown: model.welcome != nil) { model.dismissWelcome() }
    }
}

/// The open row of "Add another ChatGPT account": its name, then "Save and sign in".
private struct AccountForm: View {
    @Bindable var model: SettingsModel

    var body: some View {
        if let draft = model.accountDraft {
            Card(padded: true) {
                VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
                    LowField(
                        "Name",
                        text: Binding(
                            get: { model.accountDraft?.name ?? "" },
                            set: { model.accountDraft?.name = $0 }),
                        placeholder: "chatgpt-work", help: SignIn.addAccountHelp,
                        error: draft.error)
                    HStack(spacing: Tokens.Space.sp8) {
                        LowButton(
                            "Save and sign in", variant: .primary, isLoading: draft.isSaving
                        ) {
                            Task { await model.saveAccount() }
                        }
                        .disabled(draft.name.trimmingCharacters(in: .whitespaces).isEmpty)
                        LowButton("Cancel", variant: .ghost) { model.cancelAccount() }
                    }
                }
            }
        }
    }
}

/// A ChatGPT account: who is signed in (never a token), and "Continue with ChatGPT" (text
/// only until the approved mark exists), "Sign out", "Enable ChatGPT plan usage" and
/// "Register again"; while the browser is open, Cancel and "Open the page again".
private struct AccountRow: View {
    let model: SettingsModel
    let provider: SettingsProvider
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp16) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                Text(provider.name).lowFont(.uiMedium).foregroundStyle(look.color(.text))
                status
                if let error = model.signInError(provider.id) {
                    HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp6) {
                        LowIcon(.error, size: .small)
                        Text(error).lowFont(.small).fixedSize(horizontal: false, vertical: true)
                    }
                    .foregroundStyle(look.color(.error))
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            actions
        }
        .padding(.vertical, Tokens.Space.sp8)
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(minHeight: look.scaled(SettingsMetrics.providerRow))
        .settingsHighlight(model.isHighlighted("provider.\(provider.id)"))
        .id("provider.\(provider.id)")
    }

    private var account: Account? {
        if case .account(let account, _) = provider.kind { return account }
        return nil
    }

    @ViewBuilder private var status: some View {
        HStack(spacing: Tokens.Space.sp6) {
            if model.isSigningIn(provider.id) {
                LowGlyph(.spinner)
            } else if SignIn.isReady(account) {
                LowGlyph(.check).foregroundStyle(look.color(.success))
            }
            Text(model.statusLine(provider)).lowFont(.small)
        }
        .foregroundStyle(look.color(.textMuted))
    }

    @ViewBuilder private var actions: some View {
        let id = provider.id
        HStack(spacing: Tokens.Space.sp8) {
            if case .waiting = model.signIns[id] {
                LowButton(SignIn.openAgain, variant: .ghost, size: .small) {
                    model.reopenSignInPage(id)
                }
                LowButton("Cancel", size: .small) { Task { await model.cancelSignIn(id) } }
            } else {
                let busy = model.isSigningIn(id)
                switch account?.state {
                case .signedIn?:
                    if !SignIn.isReady(account) {
                        LowButton(SignIn.enablePlanUse, variant: .primary, size: .small) {
                            Task { await model.signIn(id, consent: true) }
                        }
                        .disabled(busy)
                    }
                    LowButton(SignIn.signOut, size: .small, isLoading: busy) {
                        Task { await model.signOut(id) }
                    }
                    .disabled(busy)
                default:
                    LowButton(SignIn.button, variant: .primary, size: .small) {
                        Task { await model.signIn(id) }
                    }
                    .disabled(busy)
                }
                // After a failure too: a timed-out sign-in says to choose it.
                if account?.state != SignInState.none || model.signInError(id) != nil {
                    LowButton(SignIn.registerAgain, variant: .ghost, size: .small) {
                        Task { await model.signIn(id, fresh: true) }
                    }
                    .disabled(busy)
                }
            }
        }
        .fixedSize()
    }
}

/// A ChatGPT plan account's "Let ChatGPT search the web" (`providers.<id>.web_search`, off
/// by default) with its note, and, when models refused the plan's web search, a line in
/// `warning` that says which.
private struct PlanSearchRow: View {
    let model: SettingsModel
    let provider: String
    @Environment(\.look) private var look

    var body: some View {
        let id = provider
        VStack(alignment: .leading, spacing: 0) {
            SettingsToggleRow(
                ProviderWords.planSearch, detail: ProviderWords.planSearchNote,
                isOn: Binding(
                    get: { model.planSearch(id) },
                    set: { on in Task { await model.setPlanSearch(id, on) } }))
            if let refused = model.planSearchRefused(id) {
                HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp6) {
                    LowIcon(.alert, size: .small)
                    Text(refused).lowFont(.small).fixedSize(horizontal: false, vertical: true)
                }
                .foregroundStyle(look.color(.warning))
                .padding(.horizontal, Tokens.Space.sp12)
                .padding(.bottom, Tokens.Space.sp8)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }
}

/// The state of a key check at the right of its row: "Testing…" with the still spinner,
/// then the host's words for the result.
private struct KeyTestView: View {
    let test: SettingsKeyTest?
    @Environment(\.look) private var look

    var body: some View {
        switch test {
        case .testing:
            HStack(spacing: Tokens.Space.sp6) {
                LowGlyph(.spinner)
                Text("Testing…").lowFont(.small)
            }
            .foregroundStyle(look.color(.textMuted))
            .accessibilityElement(children: .combine)
        case .done(let check, let message, _):
            if check != .works, let message {
                Text(message)
                    .lowFont(.small)
                    .foregroundStyle(look.color(check == .rejected ? .error : .warning))
                    .lineLimit(2)
            }
        case .failed(let message):
            if let message {
                Text(message).lowFont(.small).foregroundStyle(look.color(.error)).lineLimit(2)
            }
        case nil:
            EmptyView()
        }
    }
}

/// The open row of a provider taking a new key: a secret field with `eye`, "Save and test"
/// (primary, small), "Cancel" (ghost), the help line, and the check's state at the right.
/// The key is never shown back, logged or kept once saved.
private struct KeyEditor: View {
    @Bindable var model: SettingsModel
    let provider: String
    @Environment(\.look) private var look

    var body: some View {
        let testing = model.keyTests[provider] == .testing
        let empty = model.keyDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        // The buttons sit on the field's line: its bottom less half of what it is taller.
        let lift = (look.size.input - LowButton.height(.small, look: look)) / 2
        VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
            HStack(alignment: .bottom, spacing: Tokens.Space.sp8) {
                SecretField("API key", text: $model.keyDraft) { save() }
                LowButton("Save and test", variant: .primary, size: .small, isLoading: testing) {
                    save()
                }
                .disabled(empty)
                .padding(.bottom, lift)
                LowButton("Cancel", variant: .ghost, size: .small) { model.cancelKey() }
                    .padding(.bottom, lift)
            }
            HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp16) {
                if let error = model.keyError {
                    HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp6) {
                        LowIcon(.error, size: .small)
                        Text(error).lowFont(.small)
                    }
                    .foregroundStyle(look.color(.error))
                } else {
                    Text(SettingsCatalog.keyHelp(fileStore: model.fileStore))
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                }
                Spacer(minLength: 0)
                KeyTestView(test: model.keyTests[provider])
            }
        }
    }

    private func save() {
        Task { await model.saveAndTestKey() }
    }
}

/// The open row of "Add an OpenAI-compatible server", or of a server being edited: its
/// name, its address and an optional key.
private struct ServerForm: View {
    @Bindable var model: SettingsModel
    @Environment(\.look) private var look

    var body: some View {
        if let draft = model.serverDraft {
            let ready =
                !draft.name.trimmingCharacters(in: .whitespaces).isEmpty
                && !draft.address.trimmingCharacters(in: .whitespaces).isEmpty
            Card(padded: true) {
                VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
                    LowField(
                        "Name", text: binding(\.name), placeholder: "lab",
                        help: draft.isNew ? "The provider's id in config.toml" : nil,
                        isReadOnly: !draft.isNew)
                    LowField(
                        "Address", text: binding(\.address),
                        placeholder: "http://10.0.0.5:8000/v1")
                    SecretField(
                        "API key", text: binding(\.key),
                        help: "Optional. " + SettingsCatalog.keyHelp(fileStore: model.fileStore),
                        error: draft.error)
                    HStack(spacing: Tokens.Space.sp8) {
                        LowButton("Save", variant: .primary, isLoading: draft.isSaving) {
                            Task { await model.saveServer() }
                        }
                        .disabled(!ready)
                        LowButton("Cancel", variant: .ghost) { model.cancelServer() }
                    }
                }
            }
        }
    }

    private func binding(_ field: WritableKeyPath<SettingsServerDraft, String>) -> Binding<String> {
        Binding(
            get: { model.serverDraft?[keyPath: field] ?? "" },
            set: { model.serverDraft?[keyPath: field] = $0 })
    }
}

/// "Default model": an outlined picker of every model to choose, grouped as the composer's
/// model picker groups them (`models.list`), each local one with its state.
private struct DefaultModelRow: View {
    let model: SettingsModel

    var body: some View {
        if let row = SettingsCatalog.row("default_model") {
            let current = model.string("default_model") ?? ""
            SettingsRow(row.label, detail: row.detail) {
                LowPicker(current, name: row.label, kind: .outlined, menu: menu(row))
            }
            .settingsHighlight(model.isHighlighted(row.id))
            .id(row.id)
            .task { if !model.modelList.isLoaded { await model.modelList.load() } }
        }
    }

    private func menu(_ row: SettingRow) -> [MenuEntry] {
        var entries: [MenuEntry] = []
        for section in model.defaultModelSections {
            entries.append(.head(section.title))
            for item in section.items {
                entries.append(
                    .item(
                        MenuItem(
                            item.name, isCurrent: item.isCurrent,
                            trailing: item.state.map { .value($0) }, id: item.model
                        ) {
                            Task { await model.change(row, to: .string(item.model)) }
                        }))
            }
        }
        return entries
    }
}

/// "Keep keys and sign-ins in": the system keychain or a private file (`[secrets] store`).
/// A change asks first, as keys already saved in the other store are not moved, and takes
/// effect when LOW restarts.
private struct SecretStoreRow: View {
    let model: SettingsModel
    @State private var asking: JSONValue?

    var body: some View {
        if let row = SettingsCatalog.row("secrets.store") {
            let note = SettingsNoteWords.note(row)
            SettingsRow(row.label, detail: note.line) {
                HStack(spacing: Tokens.Space.sp8) {
                    SettingsInfo(label: row.label, text: note.more)
                    Segmented(
                        row.label,
                        selection: Binding(
                            get: { model.current(row) ?? .null },
                            set: { value in
                                if value != model.current(row) { asking = value }
                            }),
                        segments: row.choices.map { Segment($0.value, $0.label) }
                    )
                    .fixedSize()
                }
            }
            .confirmationDialog(
                asking.map(SettingsModel.storeQuestion) ?? "",
                isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }),
                titleVisibility: .visible
            ) {
                Button(asking.map { row.label(of: $0) } ?? "") {
                    if let value = asking { Task { await model.change(row, to: value) } }
                    asking = nil
                }
            } message: {
                Text(SettingsModel.storeDetail)
            }
            .settingsHighlight(model.isHighlighted(row.id))
            .id(row.id)
        }
    }
}
