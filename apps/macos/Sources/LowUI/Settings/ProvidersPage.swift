import LowModels
import LowProtocol
import SwiftUI

/// Settings › Providers (6.4, mockups/settings-providers.html): "Use your ChatGPT plan" with
/// a row per ChatGPT account, a card with a row per provider that takes a key, "Add an
/// OpenAI-compatible server", the defaults, and where they are saved.
struct ProvidersPage: View {
    @Bindable var model: SettingsModel
    @Environment(\.look) private var look

    /// The line under the defaults, and its button.
    static let savedNote = "Saved to config.toml in place; your comments are kept."
    static let addServer = "Add an OpenAI-compatible server"
    static let defaults = "Defaults"
    static let openConfig = "Open config.toml"

    /// The buttons of a provider's row, as `ProviderRow` shows them when it is not being
    /// edited.
    static func buttons(_ provider: SettingsProvider) -> [String] {
        switch provider.kind {
        case .keyed(.missing, _): ["Add key"]
        case .keyed(.env, _): ["Test"]
        case .keyed: ["Test", "Replace", "Remove"]
        case .localServer: ["Refresh"]
        case .customServer: ["Edit", "Retry", "Remove"]
        case .account: []
        }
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

    var body: some View {
        AccountsCard(model: model)
        Card {
            let providers = model.providers
            ForEach(Array(providers.enumerated()), id: \.element.id) { i, provider in
                if i > 0 { CardDivider() }
                ProviderRow(model: model, provider: provider)
            }
        }
        if model.accountDraft != nil {
            AccountForm(model: model)
        } else {
            LowButton(SignIn.addAccount, icon: .plus) { model.addAccount() }
        }
        if model.serverDraft != nil {
            ServerForm(model: model)
        } else {
            LowButton(ProvidersPage.addServer, icon: .plus) { model.addServer() }
        }
        SettingsGroupTitle(ProvidersPage.defaults)
        Card {
            DefaultModelRow(model: model)
            CardDivider()
            CatalogRow(model, "default_effort")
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
    }
}

/// A provider's row (6.4's table): 52 high, the name in `ui_medium`, a status line in
/// `small` with a glyph, and its actions as small buttons at the right. "Add key" and
/// "Replace" open the row for a new key.
private struct ProviderRow: View {
    let model: SettingsModel
    let provider: SettingsProvider
    @Environment(\.look) private var look

    var body: some View {
        let editing = model.editingKey == provider.id
        VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
            HStack(spacing: Tokens.Space.sp16) {
                VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                    HStack(spacing: Tokens.Space.sp8) {
                        Text(provider.name)
                            .lowFont(.uiMedium)
                            .foregroundStyle(look.color(.text))
                        if let chip = chip { Chip(chip, variant: .quiet) }
                    }
                    status
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if !editing {
                    KeyTestView(test: model.keyTests[provider.id])
                    actions
                }
            }
            if editing {
                KeyEditor(model: model, provider: provider.id)
            }
        }
        .padding(.vertical, Tokens.Space.sp8)
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(minHeight: look.scaled(SettingsMetrics.providerRow))
        .settingsHighlight(model.isHighlighted("provider.\(provider.id)"))
        .id("provider.\(provider.id)")
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(A11y.provider(provider.name)))
    }

    private var chip: String? {
        switch provider.kind {
        case .keyed(.env, _): "Environment"
        case .customServer: "OpenAI-compatible"
        default: nil
        }
    }

    /// The status line, with `check` in `success` for a stored key, `dot` in `success` for a
    /// server found running, and the `error` icon in `error` for a server that does not
    /// answer.
    @ViewBuilder private var status: some View {
        let line = model.statusLine(provider)
        HStack(spacing: Tokens.Space.sp6) {
            switch provider.kind {
            case .keyed(.keychain, _), .keyed(.file, _):
                LowGlyph(.check).foregroundStyle(look.color(.success))
            case .localServer:
                LowGlyph(.dot).foregroundStyle(look.color(.success))
            case .customServer(_, false):
                LowIcon(.error, size: .small).foregroundStyle(look.color(.error))
            default:
                EmptyView()
            }
            Text(line).lowFont(.small)
        }
        .foregroundStyle(look.color(isUnreachable ? .error : .textMuted))
    }

    private var isUnreachable: Bool {
        if case .customServer(_, false) = provider.kind { return true }
        return false
    }

    @ViewBuilder private var actions: some View {
        HStack(spacing: Tokens.Space.sp8) {
            switch provider.kind {
            case .keyed(.missing, _):
                LowButton("Add key", size: .small) { model.editKey(provider.id) }
            case .keyed(.env, _):
                test
            case .keyed:
                test
                LowButton("Replace", size: .small) { model.editKey(provider.id) }
                LowButton("Remove", variant: .danger, size: .small) {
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
                LowButton("Remove", variant: .danger, size: .small) {
                    Task { await model.removeServer(provider.id) }
                }
            case .account:
                EmptyView()
            }
        }
        .fixedSize()
    }

    private var test: some View {
        LowButton("Test", size: .small, isLoading: model.keyTests[provider.id] == .testing) {
            Task { await model.testKey(provider.id) }
        }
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
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(A11y.provider(provider.name)))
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

    /// The help line (the mockup's words).
    static let help = "Stored in the system keychain. Never written to config.toml."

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
                    Text(KeyEditor.help).lowFont(.small).foregroundStyle(look.color(.textMuted))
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
                        "API key", text: binding(\.key), help: "Optional. " + KeyEditor.help,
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
