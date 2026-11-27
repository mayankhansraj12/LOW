import LowModels
import LowProtocol
import SwiftUI

/// Approvals and questions waiting for the user. (Package S4 adds the diff view, the rule
/// shown for "always", deny with feedback and keyboard handling.)
public struct ApprovalsView: View {
    let model: ApprovalsModel

    public init(model: ApprovalsModel) {
        self.model = model
    }

    public var body: some View {
        if let first = model.pending.first {
            VStack(alignment: .leading, spacing: 8) {
                switch first {
                case .approval(let a):
                    Text(a.title).font(.headline.monospaced())
                    if !a.preview.isEmpty {
                        Text(a.preview.prefix(12).map(\.t).joined(separator: "\n"))
                            .font(.caption.monospaced())
                            .lineLimit(12)
                    }
                    HStack {
                        Button("Allow once") { decide(a.id, .allowOnce) }
                            .keyboardShortcut(.defaultAction)
                        Button("Always") { decide(a.id, .allowSession) }
                        Button("Deny") { decide(a.id, .deny()) }
                    }
                case .ask(let q):
                    Text(q.question).font(.headline)
                    HStack {
                        ForEach(q.options, id: \.self) { option in
                            Button(option) { answer(q.id, option) }
                        }
                    }
                case .unknown:
                    EmptyView()
                }
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(.orange.opacity(0.08))
        }
    }

    private func decide(_ id: RequestID, _ decision: Decision) {
        Task { try? await model.decide(id, decision) }
    }

    private func answer(_ id: RequestID, _ text: String) {
        Task { try? await model.answer(id, text) }
    }
}
