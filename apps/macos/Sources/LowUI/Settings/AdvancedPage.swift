import LowModels
import LowProtocol
import SwiftUI

/// Settings › Advanced (6.4): LOW's files, the engine, falling back after a refusal,
/// diagnostics and setup; then a command's limits (`[shell]`; the shell itself is Windows'
/// alone), whether rewind covers commands with its bounds, sub-agents and their limits
/// with how many work at once on a local model, and the command the Review tab opens files
/// with. The renderer is the egui app's.
struct AdvancedPage: View {
    let model: SettingsModel

    /// Why "Restart the engine" cannot run: the app gave Settings no way to restart it.
    static let restartReason = "The engine restarts by itself when it stops."
    /// Why "Copy diagnostics" cannot run: an older host has no method that gives
    /// `low doctor`'s report.
    static let diagnosticsReason = "Run low doctor in a terminal for the report."
    /// Why "Copy diagnostics" is disabled, when it is: only after an older host answered
    /// that it has no such method.
    static func diagnosticsDisabled(_ model: SettingsModel) -> String? {
        model.diagnosticsUnsupported ? diagnosticsReason : nil
    }
    /// Why "Run setup again" cannot run: the app gave Settings no way to reach onboarding.
    static let setupReason = "Setup runs in the main window."
    /// Under a command's limits: they reach an open session at once.
    static let limitsNote = "A change applies at once, also in an open session."

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            SettingsGroupTitle("Files")
            Card {
                ForEach(Array(model.files.enumerated()), id: \.element.id) { i, file in
                    if i > 0 { CardDivider() }
                    SettingsFileRow(model: model, file: file)
                }
            }
        }
        .settingsHighlight(model.isHighlighted("advanced.files"))
        .id("advanced.files")
        Card {
            row("advanced.engine", "Engine", detail: model.engineRunning ? "Running" : "Stopped") {
                let restart = model.hooks.restartEngine
                LowButton("Restart the engine") { restart?() }
                    .disabled(restart == nil, reason: AdvancedPage.restartReason)
            }
            CardDivider()
            CatalogRow(model, "anthropic.fallbacks")
            CardDivider()
            row("advanced.diagnostics", "Diagnostics", detail: nil) {
                LowButton("Copy diagnostics", isLoading: model.copyingDiagnostics) {
                    Task { await model.copyDiagnostics() }
                }
                .disabled(
                    AdvancedPage.diagnosticsDisabled(model) != nil,
                    reason: AdvancedPage.diagnosticsDisabled(model))
            }
            CardDivider()
            row("advanced.setup", "Setup", detail: nil) {
                let setup = model.hooks.runSetup
                LowButton("Run setup again") { setup?() }
                    .disabled(setup == nil, reason: AdvancedPage.setupReason)
            }
        }
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            SettingsGroupTitle(SettingsCatalog.commands)
            Card {
                CatalogRow(model, "shell.timeout_secs")
                CardDivider()
                CatalogRow(model, "shell.max_timeout_secs")
                CardDivider()
                CatalogRow(model, "shell.background_max")
            }
            SettingsNote(AdvancedPage.limitsNote)
        }
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            SettingsGroupTitle(SettingsCatalog.rewind)
            Card {
                CatalogRow(model, "rewind.commands")
            }
            SettingsNote(model.rewindBounds)
            if let note = SettingsCatalog.row("rewind.commands")?.applies.note {
                SettingsNote(note)
            }
        }
        SettingsGroupTitle(SettingsCatalog.subAgents)
        Card {
            CatalogRow(model, "agents.enabled")
            CardDivider()
            CatalogRow(model, "agents.local")
            CardDivider()
            CatalogRow(model, "agents.parallel")
            CardDivider()
            LocalAgentsRow(model: model)
            CardDivider()
            CatalogRow(model, "agents.max_steps")
            CardDivider()
            CatalogRow(model, "agents.timeout_secs")
            CardDivider()
            CatalogRow(model, "agents.max_tokens")
            CardDivider()
            CatalogRow(model, "agents.turn_max_tokens")
            CardDivider()
            CatalogRow(model, "agents.turn_timeout_secs")
            CardDivider()
            CatalogRow(model, "agents.turn_max_cost_usd")
            CardDivider()
            NamesRow(model: model, id: "agents.tools")
        }
        SettingsGroupTitle(SettingsCatalog.review)
        Card {
            TextRow(model: model, id: "app.editor")
        }
    }

    private func row(
        _ id: String, _ label: String, detail: String?,
        @ViewBuilder control: () -> some View
    ) -> some View {
        SettingsRow(label, detail: detail, control: control)
            .settingsHighlight(model.isHighlighted(id))
            .id(id)
    }
}

/// "On this computer" (`agents.local_parallel`): how many sub-agents work at once on a
/// local model, as the host says. Shown, never typed.
private struct LocalAgentsRow: View {
    let model: SettingsModel
    @Environment(\.look) private var look

    var body: some View {
        if let row = SettingsCatalog.row("agents.local_parallel") {
            let note = SettingsNoteWords.note(row)
            SettingsRow(row.label, detail: note.line) {
                HStack(spacing: Tokens.Space.sp8) {
                    SettingsInfo(label: row.label, text: note.more)
                    Text(model.localAgentsLine)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                }
            }
            .settingsHighlight(model.isHighlighted(row.id))
            .id(row.id)
        }
    }
}

/// A file of LOW's with "Open". The credentials file is named but never opened or shown.
private struct SettingsFileRow: View {
    let model: SettingsModel
    let file: SettingsFile
    @Environment(\.look) private var look

    var body: some View {
        SettingsDetailRow(file.label) {
            if file.canOpen {
                Text(file.path)
                    .lowFont(.codeSmall)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(file.path)
            }
        } control: {
            if file.canOpen {
                LowButton("Open") { model.open(file) }
            }
        }
    }
}

/// A list of names typed into a field (`agents.tools`, `sandbox.allow_domains`): a row per
/// name with a remove button, then the field and "Add".
struct NamesRow: View {
    let model: SettingsModel
    let id: String
    @State private var draft = ""
    @Environment(\.look) private var look

    var body: some View {
        if let row = SettingsCatalog.row(id), let key = row.key {
            let names = model.list(key)
            VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                Text(row.label).lowFont(.uiMedium).foregroundStyle(look.color(.text))
                if let detail = row.detail {
                    Text(detail).lowFont(.small).foregroundStyle(look.color(.textMuted))
                }
                ForEach(names, id: \.self) { name in
                    HStack(spacing: Tokens.Space.sp8) {
                        Text(name)
                            .lowFont(.codeSmall)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        IconButton(.trash, name: "Remove \(name)", size: .small) {
                            Task { await model.removeName(name, from: key) }
                        }
                    }
                    .frame(minHeight: look.scaled(SettingsMetrics.ruleRow))
                }
                HStack(spacing: Tokens.Space.sp8) {
                    LowField(
                        name: "New name, \(row.label)", text: $draft, size: .small, onSubmit: add)
                    LowButton("Add", action: add)
                        .disabled(draft.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
            .padding(.vertical, Tokens.Space.sp8)
            .padding(.horizontal, Tokens.Space.sp12)
            .settingsHighlight(model.isHighlighted(id))
            .id(id)
        }
    }

    private func add() {
        let name = draft
        draft = ""
        if let key = SettingsCatalog.row(id)?.key {
            Task { await model.addName(name, to: key) }
        }
    }
}

/// A line of text (`app.editor`): written when Return is pressed or the field loses focus;
/// an empty one takes the key out of config.toml and means the placeholder.
private struct TextRow: View {
    let model: SettingsModel
    let id: String
    @State private var text = ""
    @FocusState private var focused: Bool

    var body: some View {
        if let row = SettingsCatalog.row(id), let key = row.key,
            case .text(let placeholder) = row.control
        {
            let note = SettingsNoteWords.note(row)
            SettingsRow(row.label, detail: note.line) {
                HStack(spacing: Tokens.Space.sp8) {
                    SettingsInfo(label: row.label, text: note.more)
                    LowField(
                        name: row.label, text: $text, placeholder: placeholder, size: .small,
                        onSubmit: { write(key) }
                    )
                    .focused($focused)
                    .frame(width: LowPicker.width)
                }
            }
            .onAppear { text = model.string(key) ?? "" }
            .onChange(of: focused) { _, now in
                if !now { write(key) }
            }
            .settingsHighlight(model.isHighlighted(id))
            .id(id)
        }
    }

    private func write(_ key: String) {
        Task { await model.setText(text, for: key) }
    }
}
