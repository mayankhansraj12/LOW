import LowModels
import LowProtocol
import SwiftUI

/// Settings › Permissions (6.4): the default mode as radio cards, the OS sandbox (its
/// switches, its status with "Check again" and its probes), the allow, ask and deny rules
/// (each checked by the host's parser before it is added), the folders LOW may also write
/// to, Allow everything's confirmations ("Forget confirmations"), and what is always
/// protected.
struct PermissionsPage: View {
    let model: SettingsModel

    var body: some View {
        DefaultModeGroup(model: model)
        SandboxGroup(model: model)
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            SettingsGroupTitle("Rules")
            SettingsNote(SettingsCatalog.rulesHelp)
        }
        RuleCard(model: model, list: "permissions.allow")
        RuleCard(model: model, list: "permissions.ask")
        RuleCard(model: model, list: "permissions.deny")
        FoldersGroup(model: model)
        AllowEverythingGroup(model: model)
        if let row = SettingsCatalog.row("permissions.protected") {
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                SettingsGroupTitle(row.label)
                Card(padded: true) {
                    Text(row.detail ?? "")
                        .lowFont(.ui)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .settingsHighlight(model.isHighlighted(row.id))
            .id(row.id)
        }
    }
}

/// "Default mode": a radio card per mode with the mode picker's descriptions (Allow
/// everything applies only in folders where it was confirmed), and the line on auto mode
/// under them.
private struct DefaultModeGroup: View {
    let model: SettingsModel

    var body: some View {
        if let row = SettingsCatalog.row("permissions.default_mode") {
            let selection = Binding<JSONValue>(
                get: { model.current(row) ?? "ask" },
                set: { value in Task { await model.change(row, to: value) } })
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                SettingsGroupTitle(row.label)
                RadioCardGroup(
                    row.label, selection: selection,
                    options: model.defaultModeChoices(row).map {
                        RadioCardGroup.Option($0.value, $0.label, detail: $0.detail ?? "")
                    }, layout: .row)
                if let note = row.detail {
                    SettingsNote(note)
                }
            }
            .settingsHighlight(model.isHighlighted(row.id))
            .id(row.id)
        }
    }
}

/// A card of rules ("Allow", "Ask first", "Deny"): each rule a row 32 high in `code_small`
/// with a small `trash` button, then a field and "Add". A rule that does not parse leaves
/// the field in its error state with the parser's message.
private struct RuleCard: View {
    let model: SettingsModel
    let list: String
    @Environment(\.look) private var look

    var body: some View {
        if let row = SettingsCatalog.row(list) {
            let rules = model.list(list)
            Card {
                Text(row.label)
                    .lowFont(.uiMedium)
                    .foregroundStyle(look.color(.text))
                    .padding(.horizontal, Tokens.Space.sp12)
                    .padding(.vertical, Tokens.Space.sp8)
                    .accessibilityAddTraits(.isHeader)
                ForEach(rules, id: \.self) { rule in
                    CardDivider()
                    HStack(spacing: Tokens.Space.sp8) {
                        Text(rule)
                            .lowFont(.codeSmall)
                            .foregroundStyle(look.color(.text))
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        IconButton(.trash, name: "Remove \(rule)", size: .small) {
                            Task { await model.removeRule(rule, from: list) }
                        }
                    }
                    .padding(.horizontal, Tokens.Space.sp12)
                    .frame(minHeight: look.scaled(SettingsMetrics.ruleRow))
                }
                CardDivider()
                HStack(alignment: .top, spacing: Tokens.Space.sp8) {
                    RuleField(
                        name: "New rule, \(row.label)", text: draft, error: model.ruleErrors[list]
                    ) {
                        add()
                    }
                    LowButton("Add") { add() }
                        .disabled((model.ruleDrafts[list] ?? "").isEmpty)
                }
                .padding(.vertical, Tokens.Space.sp8)
                .padding(.horizontal, Tokens.Space.sp12)
            }
            .settingsHighlight(model.isHighlighted(list))
            .id(list)
        }
    }

    private var draft: Binding<String> {
        Binding(
            get: { model.ruleDrafts[list] ?? "" },
            set: { model.editRule($0, in: list) })
    }

    private func add() {
        Task { await model.addRule(to: list) }
    }
}

/// "Folders LOW may also write to": a row per folder with a remove button, and "Add a
/// folder…".
private struct FoldersGroup: View {
    let model: SettingsModel
    @Environment(\.look) private var look

    var body: some View {
        if let row = SettingsCatalog.row("permissions.add_dirs") {
            let folders = model.list("permissions.add_dirs")
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                SettingsGroupTitle(row.label)
                if !folders.isEmpty {
                    Card {
                        ForEach(Array(folders.enumerated()), id: \.element) { i, path in
                            if i > 0 { CardDivider() }
                            HStack(spacing: Tokens.Space.sp8) {
                                LowIcon(.folder).foregroundStyle(look.color(.textMuted))
                                Text(path)
                                    .lowFont(.codeSmall)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                IconButton(.trash, name: "Remove \(path)", size: .small) {
                                    Task { await model.removeFolder(path) }
                                }
                            }
                            .padding(.horizontal, Tokens.Space.sp12)
                            .frame(minHeight: look.scaled(SettingsMetrics.ruleRow))
                        }
                    }
                }
                LowButton("Add a folder…", icon: .plus) {
                    Task { await model.addFolder() }
                }
            }
            .settingsHighlight(model.isHighlighted(row.id))
            .id(row.id)
        }
    }
}

/// "Sandbox" (wave 5 plan 4.7, plan-windows-shell 2.5): the switch, the network as Off, On
/// or Allowlist, the allowlist's sets (a switch each) and other domains, then the status
/// line with "Check again", the allowlist and the readers as the sandbox holds them, and
/// the probes under "Details".
private struct SandboxGroup: View {
    let model: SettingsModel
    @State private var sandbox: SandboxModel?
    @State private var details = false
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            SettingsGroupTitle("Sandbox")
            Card {
                CatalogRow(model, "sandbox.enabled")
                CardDivider()
                CatalogRow(model, "sandbox.network")
                CardDivider()
                AllowSetsRows(model: model)
                CardDivider()
                NamesRow(model: model, id: "sandbox.allow_domains")
                CardDivider()
                status
            }
            .settingsHighlight(model.isHighlighted("sandbox.status"))
            .id("sandbox.status")
            if let row = SettingsCatalog.row("sandbox.status") {
                SettingsNote(row.detail ?? "")
            }
        }
        .task {
            let m = sandbox ?? SandboxModel(settings: model)
            sandbox = m
            await m.load()
        }
    }

    @ViewBuilder private var status: some View {
        let current = sandbox?.status
        let lines = [SandboxModel.line(current)] + model.sandboxLines(current)
        SettingsRow("Sandbox status", detail: lines.joined(separator: "\n")) {
            LowButton(
                sandbox?.buttonTitle ?? "Check again", size: .small,
                isLoading: sandbox?.checking ?? false
            ) {
                Task { await sandbox?.check() }
            }
            .disabled(sandbox == nil || sandbox?.checking == true)
        }
        let probes = SandboxModel.probeLines(current)
        if !probes.isEmpty {
            Disclosure(isExpanded: $details, name: "Details") {
                Text("Details").lowFont(.ui).foregroundStyle(look.color(.text))
            } content: {
                VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
                    ForEach(probes, id: \.self) { line in
                        Text(line)
                            .lowFont(.small)
                            .foregroundStyle(look.color(.textMuted))
                            .textSelection(.enabled)
                    }
                }
                .padding(.bottom, Tokens.Space.sp8)
            }
            .padding(.horizontal, Tokens.Space.sp12)
        }
    }
}

/// The allowlist's sets (`[sandbox] allow_sets`): the row's label and detail, then a switch
/// a set with its domains (and GitHub's note). The whole list is written on each change.
private struct AllowSetsRows: View {
    let model: SettingsModel
    @Environment(\.look) private var look

    var body: some View {
        if let row = SettingsCatalog.row("sandbox.allow_sets") {
            VStack(alignment: .leading, spacing: 0) {
                SettingsRow(row.label, detail: row.detail) { EmptyView() }
                ForEach(SettingsCatalog.allowSets) { set in
                    SettingsToggleRow(
                        set.label, detail: set.line,
                        isOn: Binding(
                            get: { model.setIsOn(set.name) },
                            set: { on in Task { await model.setAllowSet(set.name, on: on) } }))
                }
            }
            .settingsHighlight(model.isHighlighted(row.id))
            .id(row.id)
        }
    }
}

/// "Allow everything": in how many projects the mode was confirmed, and "Forget
/// confirmations", which asks first and is disabled while no project is confirmed. Every
/// project asks again afterwards; a session in the mode stays in it.
private struct AllowEverythingGroup: View {
    let model: SettingsModel
    @State private var asking = false

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            SettingsGroupTitle(SettingsModel.allowEverything)
            Card {
                SettingsRow(
                    model.acks == nil
                        ? SettingsModel.allowEverything : SettingsModel.acksLine(model.acks),
                    detail: SettingsModel.forgetDetail
                ) {
                    LowButton(A11y.forgetConfirmations, isLoading: model.forgettingAcks) {
                        asking = true
                    }
                    .fixedSize()
                    .disabled(
                        model.acks == nil || model.forgetReason != nil,
                        reason: model.forgetReason
                    )
                    .confirmationDialog(
                        SettingsModel.forgetQuestion, isPresented: $asking,
                        titleVisibility: .visible
                    ) {
                        Button(SettingsModel.forgetConfirmations, role: .destructive) {
                            Task { await model.forgetConfirmations() }
                        }
                    } message: {
                        Text(SettingsModel.forgetDetail)
                    }
                }
            }
        }
        .task { await model.loadAcks() }
        .settingsHighlight(model.isHighlighted(SettingsModel.allowEverythingRow))
        .id(SettingsModel.allowEverythingRow)
    }
}
