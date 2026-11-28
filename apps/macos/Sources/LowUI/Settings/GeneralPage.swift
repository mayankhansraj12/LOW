import LowModels
import LowProtocol
import SwiftUI

/// Settings › General (6.4): the default view, what LOW does when it starts, the send key,
/// notifications, the `low` command and update checks.
struct GeneralPage: View {
    let model: SettingsModel

    var body: some View {
        Card {
            CatalogRow(model, "app.default_view")
            CardDivider()
            CatalogRow(model, "app.on_start")
            CardDivider()
            CatalogRow(model, "app.send_key")
        }
        Card {
            if model.notificationsTurnedOff {
                // 6.7 rule 6: the system refused; its settings can turn them on.
                SettingsRow(SettingsModel.notificationsOffText) {
                    LowButton(SettingsModel.openNotificationSettings) {
                        model.openNotificationSettings()
                    }
                }
                CardDivider()
            }
            CatalogRow(model, "app.notify.finished")
            CardDivider()
            CatalogRow(model, "app.notify.needs_user")
            CardDivider()
            CatalogRow(model, "app.notify.failed")
            CardDivider()
            CatalogRow(model, "app.notify.downloads")
            CardDivider()
            CatalogRow(model, "app.notify.background_only")
            CardDivider()
            CatalogRow(model, "app.notify.sound")
        }
        Card {
            LowCommandRow(model: model)
            CardDivider()
            UpdatesRow(model: model)
        }
    }
}

/// "The `low` command": where it is installed, or a button that installs it.
private struct LowCommandRow: View {
    let model: SettingsModel

    /// Why "Install…" cannot run: the app gave Settings no way to install it.
    static let installReason = "Installing the command is not built into this app yet."

    var body: some View {
        let installed = model.lowCommandInstalled
        SettingsRow(
            "The low command",
            detail: installed ? "Installed at \(SettingsCatalog.lowCommandPath)" : nil
        ) {
            if !installed {
                let install = model.hooks.installCommand
                LowButton("Install…") { install?() }
                    .disabled(install == nil, reason: LowCommandRow.installReason)
            }
        }
        .settingsHighlight(model.isHighlighted("general.low_command"))
        .id("general.low_command")
    }
}

/// "Check for updates": `[app] check_updates` is not in config.toml yet, so its picker and
/// "Check now" are disabled and say why.
private struct UpdatesRow: View {
    let model: SettingsModel

    var body: some View {
        if let row = SettingsCatalog.row("app.check_updates") {
            let reason = model.unavailableReason(row)
            SettingsRow(row.label, detail: row.detail) {
                HStack(spacing: Tokens.Space.sp8) {
                    ChoicePicker(model: model, row: row, choices: row.choices)
                    LowButton("Check now") {}
                }
                .fixedSize()
                .disabled(reason != nil, reason: reason)
            }
            .settingsHighlight(model.isHighlighted(row.id))
            .id(row.id)
        }
    }
}
