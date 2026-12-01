import LowModels
import LowProtocol
import SwiftUI

/// Settings › MCP servers (wave 5 plan 1.10): which project's servers to show, then one card
/// per server: its name, chips (`yours` or `this project`, `stdio` or `http`), the state's
/// words and the Enabled toggle; the command line or URL cut in the middle; what the state
/// means; the Tools disclosure; and Refresh tools, Set key… or Remove key, and Show log.
/// "Limits" says how many tools and how many tokens of their descriptions a session is
/// offered, and when an idle server stops. The foot says where servers are added.
struct McpPage: View {
    let model: SettingsModel
    @State private var mcp: McpModel?

    /// The rows of "Limits", in order.
    static let limits = SettingsCatalog.rows(in: .mcp)
        .filter { $0.group == SettingsCatalog.limits }.map(\.id)

    var body: some View {
        SettingsNote(McpModel.intro)
        if let mcp {
            McpServers(mcp: mcp, projects: model.projects)
        }
        SettingsGroupTitle(SettingsCatalog.limits)
        Card {
            ForEach(Array(McpPage.limits.enumerated()), id: \.element) { i, id in
                if i > 0 { CardDivider() }
                CatalogRow(model, id)
            }
        }
        if let note = SettingApplies.note(McpPage.limits.compactMap(SettingsCatalog.row)) {
            SettingsNote(note)
        }
        SettingsNote(McpModel.foot + " See docs/mcp.md.")
            .task {
                if mcp == nil {
                    let m = model.makeMcpModel()
                    mcp = m
                    await m.load()
                }
            }
    }
}

private struct McpServers: View {
    let mcp: McpModel
    let projects: [Project]
    @Environment(\.look) private var look

    var body: some View {
        if !projects.isEmpty {
            LowPicker(
                projectLabel, name: "Project",
                menu: [
                    .item(
                        MenuItem("Your servers only", isCurrent: mcp.project == nil) { choose(nil) }
                    )
                ]
                    + projects.map { p in
                        .item(MenuItem(p.name, isCurrent: mcp.project == p.id) { choose(p.id) })
                    })
        }
        if let error = mcp.error {
            Text(error).lowFont(.ui).foregroundStyle(look.color(.error))
        }
        if mcp.loaded && mcp.servers.isEmpty {
            Card(padded: true) {
                VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                    SettingsNote(McpModel.empty)
                    Text(McpModel.example)
                        .lowFont(.codeSmall)
                        .foregroundStyle(look.color(.text))
                        .textSelection(.enabled)
                }
            }
        }
        ForEach(mcp.servers, id: \.self) { server in
            McpCard(mcp: mcp, server: server)
        }
    }

    private var projectLabel: String {
        projects.first { $0.id == mcp.project }?.name ?? "Your servers only"
    }

    private func choose(_ project: ProjectID?) {
        mcp.project = project
        Task { await mcp.load() }
    }
}

private struct McpCard: View {
    let mcp: McpModel
    let server: McpServer
    @Environment(\.look) private var look

    var body: some View {
        Card(padded: true) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                HStack(spacing: Tokens.Space.sp8) {
                    Text(server.name)
                        .lowFont(.code)
                        .foregroundStyle(look.color(.textStrong))
                        .accessibilityAddTraits(.isHeader)
                    ForEach(McpModel.chips(server), id: \.self) { Chip($0, variant: .quiet) }
                    Chip(McpModel.stateWords(server.state), variant: variant)
                    Spacer()
                    LowToggle("Enabled", isOn: enabled)
                        .disabled(!McpModel.canToggle(server))
                }
                Text(McpModel.cutMiddle(server.target, 72))
                    .lowFont(.codeSmall)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(1)
                    .textSelection(.enabled)
                Text(McpModel.detailLine(server))
                    .lowFont(.ui)
                    .foregroundStyle(look.color(.text))
                    .fixedSize(horizontal: false, vertical: true)
                if let failed = mcp.failed, failed.server == server.name {
                    Text(failed.message).lowFont(.small).foregroundStyle(look.color(.error))
                }
                if !server.tools.isEmpty {
                    Disclosure(
                        isExpanded: toolsOpen, name: "Tools", value: "\(server.tools.count)"
                    ) {
                        Text("Tools (\(server.tools.count))").lowFont(.uiMedium)
                    } content: {
                        VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
                            ForEach(server.tools, id: \.self) { tool in
                                McpToolLine(tool: tool)
                            }
                        }
                    }
                }
                if mcp.keyEdit == server.name {
                    KeyRow(mcp: mcp, server: server.name)
                }
                HStack(spacing: Tokens.Space.sp8) {
                    LowButton(
                        "Refresh tools", size: .small,
                        isLoading: mcp.refreshing.contains(server.name)
                    ) {
                        Task { await mcp.refresh(server.name) }
                    }
                    .disabled(!McpModel.canRefresh(server))
                    if McpModel.hasSavedKey(server) {
                        LowButton("Remove key", variant: .ghost, size: .small) {
                            Task { await mcp.removeKey(server.name) }
                        }
                    } else {
                        LowButton("Set key…", variant: .ghost, size: .small) {
                            mcp.editKey(server.name)
                        }
                    }
                    if !(server.log ?? []).isEmpty {
                        let open = mcp.openLog.contains(server.name)
                        LowButton(open ? "Hide log" : "Show log", variant: .ghost, size: .small) {
                            mcp.toggleLog(server.name)
                        }
                    }
                }
                if mcp.openLog.contains(server.name), let log = server.log, !log.isEmpty {
                    Text(log.joined(separator: "\n"))
                        .lowFont(.codeSmall)
                        .foregroundStyle(look.color(.textMuted))
                        .textSelection(.enabled)
                }
            }
        }
    }

    private var variant: ChipVariant {
        switch McpModel.dot(server.state) {
        case .ok: .ok
        case .busy: .accent
        case .warn: .warn
        case .error: .err
        case .off: .quiet
        }
    }

    private var enabled: Binding<Bool> {
        Binding(
            get: { server.enabled },
            set: { on in Task { await mcp.setEnabled(server.name, on) } })
    }

    private var toolsOpen: Binding<Bool> {
        Binding(
            get: { mcp.openTools.contains(server.name) },
            set: { _ in mcp.toggleTools(server.name) })
    }
}

private struct McpToolLine: View {
    let tool: McpTool
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
            HStack(spacing: Tokens.Space.sp8) {
                Text(tool.name).lowFont(.codeSmall).foregroundStyle(look.color(.text))
                Text(McpModel.toolStatus(tool)).lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
            }
            if let d = tool.description {
                Text(d).lowFont(.small).foregroundStyle(look.color(.textMuted))
                    .fixedSize(horizontal: false, vertical: true)
            }
            let hints = McpModel.hintWords(tool)
            if !hints.isEmpty {
                HStack(spacing: Tokens.Space.sp4) {
                    ForEach(hints, id: \.self) { Chip($0, variant: .quiet) }
                }
            }
        }
    }
}

private struct KeyRow: View {
    let mcp: McpModel
    let server: String

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
            HStack(alignment: .top, spacing: Tokens.Space.sp8) {
                SecretField("Key for \(server)", text: draft, onSubmit: save)
                LowButton("Save", variant: .primary, size: .small, action: save)
                LowButton("Cancel", variant: .ghost, size: .small) { mcp.cancelKey() }
            }
            SettingsNote(McpModel.keyHelp)
        }
    }

    private var draft: Binding<String> {
        Binding(get: { mcp.keyDraft }, set: { mcp.keyDraft = $0 })
    }

    private func save() {
        Task { await mcp.saveKey() }
    }
}
