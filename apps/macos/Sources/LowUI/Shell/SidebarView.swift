import LowModels
import LowProtocol
import SwiftUI

/// Projects and their sessions, with status dots. (Package S2.)
public struct SidebarView: View {
    let model: AppModel

    public init(model: AppModel) {
        self.model = model
    }

    public var body: some View {
        let selection = Binding<SessionID?>(
            get: { model.selection },
            set: { id in Task { await model.select(id) } })
        List(selection: selection) {
            ForEach(model.projects) { project in
                Section(project.name) {
                    ForEach(model.sessionsByProject[project.id] ?? []) { row in
                        SessionRowView(row: row).tag(row.id)
                    }
                }
            }
        }
        .listStyle(.sidebar)
        .safeAreaInset(edge: .bottom) { SidebarFooter(model: model.jobs) }
    }
}

struct SessionRowView: View {
    let row: SessionRow

    var body: some View {
        HStack(spacing: 8) {
            Circle()
                .fill(color)
                .frame(width: 7, height: 7)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(row.title.isEmpty ? "New session" : row.title).lineLimit(1)
                Text(row.model).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityValue(row.status.rawValue)
    }

    private var color: Color {
        switch row.status {
        case .running, .starting: .blue
        case .needsApproval, .asked: .orange
        case .failed: .red
        case .finished: .green
        default: .clear
        }
    }
}
