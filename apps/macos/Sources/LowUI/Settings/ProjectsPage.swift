import LowModels
import LowProtocol
import SwiftUI

/// Settings › Projects (6.4): a row per project with its folder, "Trusted" and "Pinned",
/// and a `more` menu; then "Add a project…". Trusting a folder and removing a project ask
/// first (4.3).
struct ProjectsPage: View {
    @Bindable var model: SettingsModel

    /// What removing a project leaves alone (6.4).
    static let removalNote = "The folder and its files are not touched."
    /// What trusting a project does (6.4: "the project's own rules and commands apply").
    static let trustNote = "The project's own rules and commands will apply."

    var body: some View {
        if !model.projects.isEmpty {
            Card {
                ForEach(Array(model.projects.enumerated()), id: \.element.id) { i, project in
                    if i > 0 { CardDivider() }
                    ProjectRow(model: model, project: project)
                }
            }
        }
        LowButton("Add a project…", icon: .plus) {
            Task { await model.addProject() }
        }
        .confirmationDialog(
            trustTitle, isPresented: isPresented(\.confirmingTrust), titleVisibility: .visible
        ) {
            Button("Trust") { Task { await model.confirmTrust() } }
            Button("Cancel", role: .cancel) { model.confirmingTrust = nil }
        } message: {
            Text(ProjectsPage.trustNote)
        }
        .confirmationDialog(
            removalTitle, isPresented: isPresented(\.confirmingRemoval),
            titleVisibility: .visible
        ) {
            Button("Remove", role: .destructive) { Task { await model.confirmRemoval() } }
            Button("Cancel", role: .cancel) { model.confirmingRemoval = nil }
        } message: {
            Text(ProjectsPage.removalNote)
        }
    }

    private func name(_ id: ProjectID?) -> String {
        model.projects.first { $0.id == id }?.name ?? ""
    }

    private var trustTitle: String { "Trust \(name(model.confirmingTrust))?" }
    private var removalTitle: String { "Remove \(name(model.confirmingRemoval)) from LOW?" }

    private func isPresented(_ field: ReferenceWritableKeyPath<SettingsModel, ProjectID?>)
        -> Binding<Bool>
    {
        Binding(
            get: { model[keyPath: field] != nil },
            set: { if !$0 { model[keyPath: field] = nil } })
    }
}

/// A project (6.4): the `folder` icon, the name (double click to rename), the path in
/// `code_small` `text_muted`; "Trusted" and "Pinned"; a `more` menu. A missing folder shows
/// the `alert` icon and "Locate…".
private struct ProjectRow: View {
    @Bindable var model: SettingsModel
    let project: Project
    @FocusState private var renaming: Bool
    @Environment(\.look) private var look

    /// Why "Locate…" cannot run: the host has no way to move a project to another folder.
    static let locateReason = "LOW cannot point a project at another folder yet."

    var body: some View {
        let missing = model.isMissing(project)
        HStack(spacing: Tokens.Space.sp12) {
            LowIcon(missing ? .alert : .folder)
                .foregroundStyle(look.color(missing ? .warning : .textMuted))
            VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                if model.renaming == project.id {
                    LowField(
                        name: "Name of \(project.name)", text: $model.renameDraft, size: .small
                    ) {
                        Task { await model.finishRenaming() }
                    }
                    .focused($renaming)
                    .onAppear { renaming = true }
                    .onExitCommand { model.cancelRenaming() }
                } else {
                    Text(project.name)
                        .lowFont(.uiMedium)
                        .foregroundStyle(look.color(.text))
                        .onTapGesture(count: 2) { model.startRenaming(project.id) }
                }
                Text(project.path)
                    .lowFont(.codeSmall)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(project.path)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if missing {
                LowButton("Locate…", size: .small) {}
                    .disabled(true, reason: ProjectRow.locateReason)
            }
            if project.trustPending {
                // Undecided: LOW asks before its first session.
                Text(TrustModel.notDecided)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
            }
            LowToggle("Trusted", isOn: binding(trusted: true))
            LowToggle("Pinned", isOn: binding(trusted: false))
            IconButton(.more, name: A11y.moreActions, size: .small, menu: menu)
        }
        .padding(.vertical, Tokens.Space.sp8)
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(minHeight: look.scaled(48))
        .settingsHighlight(model.isHighlighted("project.\(project.id.rawValue)"))
        .id("project.\(project.id.rawValue)")
        .lowContextMenu(menu)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(A11y.project(project.name)))
    }

    private func binding(trusted: Bool) -> Binding<Bool> {
        let id = project.id
        return Binding(
            get: {
                let current = model.projects.first { $0.id == id }
                return (trusted ? current?.trusted : current?.pinned) ?? false
            },
            set: { on in
                Task {
                    if trusted {
                        await model.setTrusted(id, on)
                    } else {
                        await model.setPinned(id, on)
                    }
                }
            })
    }

    private var menu: [MenuEntry] {
        let id = project.id
        return [
            .item(MenuItem("Rename") { model.startRenaming(id) }),
            .item(MenuItem("Show in the file manager") { model.showInFileManager(id) }),
            .separator,
            .item(
                MenuItem(
                    "Remove from LOW…", detail: ProjectsPage.removalNote, isDestructive: true
                ) { model.askToRemove(id) }),
        ]
    }
}
