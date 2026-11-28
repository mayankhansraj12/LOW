import LowModels
import LowProtocol
import SwiftUI

/// Settings › Permissions (6.4): the default mode as radio cards, the allow, ask and deny
/// rules (each checked by the host's parser before it is added), the folders LOW may also
/// write to, and what is always protected.
struct PermissionsPage: View {
    let model: SettingsModel

    var body: some View {
        DefaultModeGroup(model: model)
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            SettingsGroupTitle("Sandbox")
            Card {
                CatalogRow(model, "sandbox.enabled")
                CardDivider()
                CatalogRow(model, "sandbox.network")
            }
            if let row = SettingsCatalog.row("sandbox.status") {
                SettingsNote(row.detail ?? "")
            }
        }
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            SettingsGroupTitle("Rules")
            SettingsNote(SettingsCatalog.rulesHelp)
        }
        RuleCard(model: model, list: "permissions.allow")
        RuleCard(model: model, list: "permissions.ask")
        RuleCard(model: model, list: "permissions.deny")
        FoldersGroup(model: model)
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

/// "Default mode": three radio cards with the mode picker's descriptions, and the line on
/// auto mode under them.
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
                    options: row.choices.map {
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
