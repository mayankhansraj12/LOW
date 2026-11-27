import LowModels
import LowProtocol
import SwiftUI

/// Changes and the plan. (Package S5 adds the tabs: Changes with diffs, keep and revert;
/// Plan; Context; Model.)
public struct InspectorView: View {
    let model: InspectorModel

    public init(model: InspectorModel) {
        self.model = model
    }

    public var body: some View {
        List {
            Section("Changes") {
                ForEach(model.changes) { file in
                    HStack {
                        Text(file.path).lineLimit(1)
                        Spacer()
                        Text("+\(file.added) -\(file.removed)").font(.caption.monospaced())
                    }
                }
            }
            Section("Plan") {
                ForEach(Array(model.todos.enumerated()), id: \.offset) { _, todo in
                    Label(
                        todo.text, systemImage: todo.status == .done ? "checkmark.circle" : "circle"
                    )
                }
            }
        }
    }
}
