import LowModels
import LowProtocol
import SwiftUI

/// Settings › General (6.4): the default view, what LOW does when it starts, the send key,
/// notifications, attached files (plan-attachments 7.12) with the largest file and how long
/// unused ones are kept, the usage history, the `low` command and update checks.
struct GeneralPage: View {
    let model: SettingsModel

    /// The groups' titles (D2-11).
    static let start = "Start"
    static let notifications = "Notifications"
    static let lowCommand = "The low command"
    static let attachedFiles = "Attached files"

    var body: some View {
        SettingsGroupTitle(GeneralPage.start)
        Card {
            CatalogRow(model, "app.default_view")
            CardDivider()
            CatalogRow(model, "app.on_start")
            CardDivider()
            CatalogRow(model, "tools.web_search")
            CardDivider()
            CatalogRow(model, "app.send_key")
        }
        SettingsGroupTitle(GeneralPage.notifications)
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
        SettingsGroupTitle(GeneralPage.attachedFiles)
        Card {
            CatalogRow(model, "attachments.image_detail")
            CardDivider()
            CatalogRow(model, "attachments.pdf")
            CardDivider()
            CatalogRow(model, "attachments.strip_metadata")
            CardDivider()
            CatalogRow(model, "attachments.max_file_mb")
            CardDivider()
            CatalogRow(model, "attachments.keep_days")
            CardDivider()
            StorageRow(model: model)
        }
        SettingsGroupTitle(SettingsCatalog.usageHistory)
        Card {
            CatalogRow(model, "usage.record")
        }
        SettingsGroupTitle(GeneralPage.lowCommand)
        Card {
            LowCommandRow(model: model)
            CardDivider()
            UpdatesRow(model: model)
        }
    }
}

/// "Storage" (plan-attachments 7.12): what the attached files' store holds, and "Clean
/// up…", which asks first and removes the files no chat uses.
private struct StorageRow: View {
    let model: SettingsModel
    @State private var asking = false

    static let cleanUp = "Clean up…"

    var body: some View {
        let usage = model.attachUsage
        SettingsRow("Storage", detail: usage.map(SettingsModel.storageLine) ?? "…") {
            LowButton(StorageRow.cleanUp) { asking = true }
                .fixedSize()
                .disabled((usage?.unusedFiles ?? 0) == 0)
                .confirmationDialog(
                    usage.map(SettingsModel.sweepQuestion) ?? "", isPresented: $asking,
                    titleVisibility: .visible
                ) {
                    Button("Remove", role: .destructive) { Task { await model.sweepFiles() } }
                }
        }
        .task { await model.loadAttachUsage() }
        .settingsHighlight(model.isHighlighted("attachments.storage"))
        .id("attachments.storage")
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

/// "Check for updates": "Check now" asks the releases page once per click (there is no
/// schedule, decision O11), and the line under it says what was found. Disabled, with the
/// reason, while LOW has no releases address.
private struct UpdatesRow: View {
    let model: SettingsModel

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SettingsRow("Check for updates", detail: SettingsModel.updatesHelp) {
                LowButton("Check now", isLoading: model.checkingUpdates) {
                    Task { await model.checkUpdates() }
                }
                .fixedSize()
                .disabled(
                    model.updatesDisabledReason != nil, reason: model.updatesDisabledReason)
            }
            UpdateResult(model: model)
        }
        .settingsHighlight(model.isHighlighted("app.check_updates"))
        .id("app.check_updates")
    }
}

/// What the last check for updates found and where the update is (General and About):
/// "Update", the download's progress with "Cancel", "Restart now", "Try again", the command
/// to copy when something else updates LOW, and "What's new" last: the only place the app
/// offers the release page.
struct UpdateResult: View {
    let model: SettingsModel
    @Environment(\.look) private var look

    var body: some View {
        if let view = model.updatesView {
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
                    HStack(spacing: Tokens.Space.sp8) {
                        if view.progress && view.fraction == nil { Spinner(.row) }
                        Text(view.line)
                            .lowFont(.ui)
                            .foregroundStyle(look.color(.textMuted))
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if let detail = view.detail {
                        Text(detail)
                            .lowFont(.small)
                            .foregroundStyle(look.color(.textMuted))
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                if let fraction = view.fraction {
                    ProgressBar(view.line, value: fraction).frame(maxWidth: 320)
                }
                if let command = view.command {
                    HStack(spacing: Tokens.Space.sp8) {
                        Text(command)
                            .lowFont(.codeSmall)
                            .foregroundStyle(look.color(.text))
                            .textSelection(.enabled)
                        LowButton("Copy", variant: .ghost, icon: .copy) {
                            model.copyUpdateCommand()
                        }
                        .fixedSize()
                    }
                }
                buttons(view)
            }
            .padding(.horizontal, Tokens.Space.sp12)
            .padding(.bottom, Tokens.Space.sp8)
        }
    }

    @ViewBuilder private func buttons(_ view: UpdatesView) -> some View {
        if view.primary != nil || view.cancel || view.whatsNew != nil {
            HStack(spacing: Tokens.Space.sp8) {
                if let primary = view.primary {
                    LowButton(
                        primary.label, variant: primary == .tryAgain ? .secondary : .primary,
                        isLoading: view.busy
                    ) {
                        Task { await model.performUpdate(primary) }
                    }
                    .fixedSize()
                    .disabled(view.busy)
                }
                if view.cancel {
                    LowButton("Cancel") { Task { await model.cancelUpdate() } }
                        .fixedSize()
                }
                if view.whatsNew != nil {
                    // A small text link, last.
                    Button(SettingsModel.whatsNew) { model.openWhatsNew() }
                        .buttonStyle(.link)
                        .lowFont(.small)
                        .help(view.whatsNew?.absoluteString ?? "")
                }
            }
        }
    }
}
