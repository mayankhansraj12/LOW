import LowModels
import LowProtocol
import SwiftUI

/// A session in the sidebar (5.13): M1's `SessionListRow` with the session's words, its
/// context menu (7.5) and its keys. Drawn again only when its item or selection changes.
struct SessionRowView: View, Equatable {
    let item: SessionItem
    let isSelected: Bool
    let model: AppModel

    nonisolated static func == (a: SessionRowView, b: SessionRowView) -> Bool {
        a.item == b.item && a.isSelected == b.isSelected
    }

    /// The context menu and the `more` button (7.5): Open · Rename · Fork · Copy resume
    /// command · Archive. Fork (F5-08) copies the whole session and shows the copy; it
    /// needs the host. "Delete…" is left out: the host cannot delete a session yet.
    static func menu(for item: SessionItem, model: AppModel) -> [MenuEntry] {
        guard !item.isPlaceholder else { return [] }
        let id = item.id
        var entries: [MenuEntry] = [
            .item(MenuItem("Open") { Task { await model.select(id) } })
        ]
        if !item.isArchived {
            entries.append(.item(MenuItem("Rename") { Task { await model.startRename(id) } }))
        }
        entries.append(
            .item(
                MenuItem(SessionRowView.fork, isEnabled: model.host == .connected) {
                    Task { await model.fork(id) }
                }))
        entries.append(.item(MenuItem("Copy resume command") { model.copyResumeCommand(id) }))
        if item.isArchived {
            let ref = OpenRef(project: item.project, id: id)
            entries.append(.item(MenuItem("Unarchive") { Task { await model.unarchive(ref) } }))
        } else {
            entries.append(.item(MenuItem("Archive") { Task { await model.requestArchive(id) } }))
        }
        return entries
    }

    /// The menu item that forks a session (8.3: "Fork").
    static let fork = "Fork"

    /// Role, name and value (8.3).
    static func descriptor(_ item: SessionItem, isSelected: Bool) -> A11yDescriptor {
        SessionListRow.descriptor(
            title: item.title, state: StatusKind(item.state), detail: item.detail,
            project: item.projectName, time: item.time, isSelected: isSelected)
    }

    var body: some View {
        let id = item.id
        SessionListRow(
            title: item.title, state: StatusKind(item.state), line2: item.line2, time: item.time,
            project: item.projectName, detail: item.detail, isSelected: isSelected,
            isUnread: item.isUnread, matched: item.matched,
            model: RowText.modelName(item.model),
            allowsAll: model.sessions.model(for: id)?.composer.mode == .allowAll,
            menu: SessionRowView.menu(for: item, model: model)
        ) {
            Task { await model.select(id) }
        }
        .disabled(item.isDisabled)
        // Backspace archives, with an "Undo" toast (5.13).
        .onKeyPress(.delete) {
            guard !item.isPlaceholder, !item.isArchived else { return .ignored }
            Task { await model.requestArchive(id) }
            return .handled
        }
    }
}

/// A project heading in the sidebar (5.13): M1's `ProjectListRow` with its context menu
/// (7.5) and its `plus` button.
struct ProjectRowView: View, Equatable {
    let head: ProjectHead
    let model: AppModel

    nonisolated static func == (a: ProjectRowView, b: ProjectRowView) -> Bool {
        a.head == b.head
    }

    /// New session here · Show in the file manager · Copy path · Pin (Unpin) · Remove from
    /// LOW…, the destructive item last after a separator. "No project" has New session here
    /// alone: it starts a session in a new scratch folder.
    static func menu(for head: ProjectHead, model: AppModel) -> [MenuEntry] {
        let id = head.id
        let pinned = head.isPinned
        if id == SidebarModel.noProject {
            return [
                .item(MenuItem("New session here") { Task { await newSession(head, model) } })
            ]
        }
        return [
            .item(MenuItem("New session here") { Task { await model.newSession(in: id) } }),
            .item(MenuItem("Show in the file manager") { model.reveal(id) }),
            .item(MenuItem("Copy path") { model.copyPath(id) }),
            .item(
                MenuItem(pinned ? "Unpin" : "Pin") { Task { await model.setPinned(id, !pinned) } }),
            .separator,
            .item(MenuItem("Remove from LOW…", isDestructive: true) { model.requestRemove(id) }),
        ]
    }

    /// Role, name and value (8.3).
    static func descriptor(_ head: ProjectHead) -> A11yDescriptor {
        ProjectListRow.descriptor(name: head.name, isOpen: head.isOpen, needYou: head.needYou)
    }

    var body: some View {
        let id = head.id
        ProjectListRow(
            name: head.name,
            isOpen: Binding(get: { head.isOpen }, set: { model.sidebar.setOpen(id, $0) }),
            sessions: head.sessions, needYou: head.needYou, isMissing: head.isMissing,
            menu: ProjectRowView.menu(for: head, model: model)
        ) {
            Task { await ProjectRowView.newSession(head, model) }
        }
    }

    /// The heading's `plus`: a session in its project, or under "No project" in a new
    /// scratch folder (`projects.scratch`).
    static func newSession(_ head: ProjectHead, _ model: AppModel) async {
        guard head.id == SidebarModel.noProject else {
            await model.newSession(in: head.id)
            return
        }
        do {
            let project = try await model.client.scratchProject()
            await model.refreshProjects()
            await model.newSession(in: project.id)
        } catch {
            model.toast("\(error)", level: .error)
        }
    }
}
