import LowModels
import LowProtocol
import SwiftUI

/// Settings › Context (6.4): compaction, the warning and compaction points, how long a tool
/// result may be, the largest window for cloud models, the memory files and their budgets,
/// the prompt cache's lifetimes, the narration reminder, the most steps for one message
/// and the skills.
struct ContextPage: View {
    let model: SettingsModel

    var body: some View {
        Card {
            CatalogRow(model, "context.auto_compact")
            CardDivider()
            CatalogRow(model, "context.warn_pct")
            CardDivider()
            CatalogRow(model, "context.compact_pct_local")
            CardDivider()
            CatalogRow(model, "context.compact_pct_cloud")
            CardDivider()
            CatalogRow(model, "context.max_read_secs_per_result")
            CardDivider()
            CatalogRow(model, "context.cloud_result_cap")
            CardDivider()
            CatalogRow(model, "context.cloud_max_tokens")
        }
        Card {
            MemoryFilesRow(model: model)
            CardDivider()
            MemoryBudgetRow(model: model)
        }
        if let group = SettingsCatalog.row("cache.stable_ttl")?.group {
            SettingsGroupTitle(group)
        }
        Card {
            CatalogRow(model, "cache.stable_ttl")
            CardDivider()
            CatalogRow(model, "cache.tail_ttl")
        }
        Card {
            CatalogRow(model, "agent.narrate")
            CardDivider()
            CatalogRow(model, "agent.max_steps")
        }
        SkillsCard(model: model)
    }
}

/// "Skills" (F5-04): the skills LOW found, each with where it comes from, its description
/// and a toggle that offers it to the model or not (`[skills] disabled`).
private struct SkillsCard: View {
    let model: SettingsModel
    @Environment(\.look) private var look

    static let title = "Skills"
    static let empty =
        "No skills yet. Put a SKILL.md in ~/.config/low/skills/<name>/ or in the project's .low/skills/<name>/."

    var body: some View {
        SettingsGroupTitle(SkillsCard.title)
        Card {
            if model.skills.isEmpty {
                Text(SkillsCard.empty)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(Tokens.Space.sp12)
            }
            ForEach(Array(model.skills.enumerated()), id: \.element.name) { i, skill in
                if i > 0 { CardDivider() }
                SettingsToggleRow(
                    skill.name,
                    detail: "\(SettingsModel.skillSource(skill)) \u{00b7} \(skill.description)",
                    isOn: Binding(
                        get: { model.skillEnabled(skill.name) },
                        set: { on in Task { await model.setSkill(skill.name, enabled: on) } }))
            }
        }
        .task { await model.loadSkills() }
    }
}

/// "Memory files": an editable list of file names, first match wins.
private struct MemoryFilesRow: View {
    @Bindable var model: SettingsModel
    @Environment(\.look) private var look

    var body: some View {
        let files = model.list("memory.files")
        VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
            Text("Memory files").lowFont(.uiMedium).foregroundStyle(look.color(.text))
            ForEach(files, id: \.self) { name in
                HStack(spacing: Tokens.Space.sp8) {
                    LowIcon(.file).foregroundStyle(look.color(.textMuted))
                    Text(name)
                        .lowFont(.codeSmall)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    IconButton(.trash, name: "Remove \(name)", size: .small) {
                        Task { await model.removeMemoryFile(name) }
                    }
                }
                .frame(minHeight: look.scaled(SettingsMetrics.ruleRow))
            }
            HStack(spacing: Tokens.Space.sp8) {
                LowField(
                    name: "New memory file", text: $model.memoryFileDraft,
                    placeholder: "AGENTS.md", size: .small, onSubmit: add)
                LowButton("Add", action: add)
                    .disabled(model.memoryFileDraft.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .padding(.vertical, Tokens.Space.sp8)
        .padding(.horizontal, Tokens.Space.sp12)
        .settingsHighlight(model.isHighlighted("memory.files"))
        .id("memory.files")
    }

    private func add() {
        Task { await model.addMemoryFile() }
    }
}

/// "Memory budget, local / cloud": two numbers, tokens.
private struct MemoryBudgetRow: View {
    let model: SettingsModel
    @Environment(\.look) private var look

    var body: some View {
        if let local = SettingsCatalog.row("memory.budget_local"),
            let cloud = SettingsCatalog.row("memory.budget_cloud"),
            case .number(let unit, let range) = local.control
        {
            SettingsRow("Memory budget, local / cloud") {
                HStack(spacing: Tokens.Space.sp8) {
                    SettingsNumberField(
                        label: local.label, value: model.numberBinding("memory.budget_local"),
                        range: range, unit: unit)
                    Text("/").lowFont(.ui).foregroundStyle(look.color(.textMuted))
                    SettingsNumberField(
                        label: cloud.label, value: model.numberBinding("memory.budget_cloud"),
                        range: range, unit: unit)
                }
            }
            .settingsHighlight(
                model.isHighlighted(local.id) || model.isHighlighted(cloud.id)
            )
            .id(local.id)
        }
    }
}
