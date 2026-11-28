import LowModels
import LowProtocol
import SwiftUI

/// Settings › Advanced (6.4): LOW's files, the engine, falling back after a refusal,
/// diagnostics and setup. The renderer is the egui app's.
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
