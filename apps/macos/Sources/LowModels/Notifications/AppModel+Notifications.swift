import Foundation
import LowProtocol
import Observation

extension AppModel {
    /// Connects the notification policy and the recent-use history to this model: the
    /// session on screen and its order of use follow the selection; notes name sessions by
    /// the sidebar's titles and projects; a click on a note selects its session; toasts
    /// stand in for notes while LOW is in front; the notify settings are read. Call once,
    /// right after `start()`: the lists are loaded by then, so a click that started LOW,
    /// held until now, finds its session.
    public func connectNotifications() {
        notifications.subject = { [weak self] id in self?.noteSubject(id) }
        notifications.onOpen = { [weak self] id in
            Task { await self?.select(id) }
        }
        notifications.onToast = { [weak self] note in
            self?.toast("\(note.note.title) · \(note.note.body)", level: note.level)
        }
        selectionChanged()
        followSelection()
        Task { await notifications.loadPrefs() }
    }

    /// A session's title and project, as the sidebar lists them.
    public func noteSubject(_ id: SessionID) -> NoteSubject? {
        for project in projects {
            if let row = sessionsByProject[project.id]?.first(where: { $0.id == id }) {
                return NoteSubject(title: row.title, project: project.name)
            }
        }
        return sessions.model(for: id)?.title.map { NoteSubject(title: $0) }
    }

    private func selectionChanged() {
        notifications.show(selection)
        if let selection { SessionHistory.use(selection, in: env.defaults) }
    }

    /// Calls `selectionChanged` after every change of `selection`, for as long as the model
    /// lives.
    private func followSelection() {
        withObservationTracking {
            _ = selection
        } onChange: { [weak self] in
            // Called before the change: read the new value on the next turn.
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.selectionChanged()
                self.followSelection()
            }
        }
    }
}
