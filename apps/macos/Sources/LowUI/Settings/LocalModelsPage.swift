import LowModels
import LowProtocol
import SwiftUI
import UniformTypeIdentifiers

/// Settings › Local models (6.4): the llama-server program, keeping models loaded, the
/// port, memory kept free, when an idle model stops, the models folder and the Hugging Face
/// token; then "Open the model manager".
struct LocalModelsPage: View {
    let model: SettingsModel

    /// Why "Open the model manager" cannot run: the app gave Settings no way to reach the
    /// main window.
    static let managerReason = "The model manager opens in the main window."

    /// The rows that apply the next time a model loads, which the note under the card says.
    static let loading = [
        "local.server_binary", "local.keep_alive", "local.port", "local.gpu_headroom_mib",
        "local.idle_minutes",
    ]

    var body: some View {
        Card {
            ServerProgramRow(model: model)
            CardDivider()
            CatalogRow(model, "local.keep_alive")
            CardDivider()
            PortRow(model: model)
            CardDivider()
            CatalogRow(model, "local.gpu_headroom_mib")
            CardDivider()
            CatalogRow(model, "local.idle_minutes")
            CardDivider()
            ModelsFolderRow(model: model)
            CardDivider()
            HFTokenRow(model: model)
        }
        if let note = SettingApplies.note(LocalModelsPage.loading.compactMap(SettingsCatalog.row)) {
            SettingsNote(note)
        }
        let open = model.hooks.openModelManager
        LowButton("Open the model manager") { open?() }
            .disabled(open == nil, reason: LocalModelsPage.managerReason)
            .task { await model.loadOverview() }
    }
}

/// "llama-server program": the path, read-only, with its state under it ("not found" in
/// `warning`), and "Locate…".
private struct ServerProgramRow: View {
    let model: SettingsModel
    @State private var choosing = false
    @Environment(\.look) private var look

    var body: some View {
        let set = model.string("local.server_binary")
        let path = set ?? model.serverBinary
        SettingsDetailRow("llama-server program") {
            if let path {
                Text(path)
                    .lowFont(.codeSmall)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .textSelection(.enabled)
                    .help(path)
            } else {
                Text("not found").lowFont(.small).foregroundStyle(look.color(.warning))
            }
        } control: {
            LowButton("Locate…") { choosing = true }
        }
        .fileImporter(isPresented: $choosing, allowedContentTypes: [.unixExecutable, .item]) {
            result in
            if case .success(let url) = result {
                Task { await model.change("local.server_binary", to: .string(url.path)) }
            }
        }
        .settingsHighlight(model.isHighlighted("local.server_binary"))
        .id("local.server_binary")
    }
}

/// "Port": Automatic or Fixed, and with Fixed a number field.
private struct PortRow: View {
    let model: SettingsModel

    var body: some View {
        if let row = SettingsCatalog.row("local.port"),
            case .automaticOrNumber(let range) = row.control
        {
            let fixed = model.portIsFixed
            SettingsRow(row.label) {
                HStack(spacing: Tokens.Space.sp8) {
                    LowPicker(
                        fixed ? "Fixed" : "Automatic", name: row.label, kind: .outlined,
                        menu: [
                            .item(
                                MenuItem(
                                    "Automatic", isCurrent: !fixed,
                                    isEnabled: model.portAutomaticReason == nil,
                                    reason: model.portAutomaticReason
                                ) { model.choosePort(fixed: false) }),
                            .item(
                                MenuItem("Fixed", isCurrent: fixed) {
                                    model.choosePort(fixed: true)
                                }),
                        ])
                    if fixed {
                        PortField(model: model, range: range)
                    }
                }
            }
            .settingsHighlight(model.isHighlighted(row.id))
            .id(row.id)
        }
    }
}

/// The port's number field: empty until a port is typed, so choosing Fixed writes nothing.
private struct PortField: View {
    let model: SettingsModel
    let range: ClosedRange<Int>
    @State private var text = ""

    var body: some View {
        let error =
            text.isEmpty
            ? nil
            : NumberField.error(text, range: range, unit: "").map {
                $0.trimmingCharacters(in: .whitespaces)
            }
        LowField(
            name: "Port", text: $text, placeholder: "8090", error: error, size: .small,
            onSubmit: write
        )
        .frame(width: LowPicker.width / 2)
        .onAppear { text = model.int("local.port").map(String.init) ?? "" }
        .onChange(of: text) { _, _ in write() }
    }

    private func write() {
        guard let port = Int(text.trimmingCharacters(in: .whitespaces)), range.contains(port),
            port != model.int("local.port")
        else { return }
        Task { await model.set("local.port", .number(Double(port))) }
    }
}

/// "Models folder": the path, and "Open".
private struct ModelsFolderRow: View {
    let model: SettingsModel
    @Environment(\.look) private var look

    var body: some View {
        SettingsDetailRow("Models folder") {
            if let folder = model.modelsFolder {
                Text(folder)
                    .lowFont(.codeSmall)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(folder)
            }
        } control: {
            LowButton("Open") { model.openFolder(model.modelsFolder ?? "") }
                .disabled(model.modelsFolder == nil)
        }
        .settingsHighlight(model.isHighlighted("local.models_folder"))
        .id("local.models_folder")
    }
}

/// "Hugging Face token": whether `HF_TOKEN` is set in the environment, never its value.
private struct HFTokenRow: View {
    let model: SettingsModel

    var body: some View {
        SettingsRow(
            "Hugging Face token",
            detail: model.hfTokenSet
                ? "HF_TOKEN is set in your environment"
                : "Not set. Only gated repositories need it."
        ) {
            EmptyView()
        }
        .settingsHighlight(model.isHighlighted("local.hf_token"))
        .id("local.hf_token")
    }
}
