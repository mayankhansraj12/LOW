import LowModels
import LowProtocol
import SwiftUI

/// The message field. (Package S4 replaces it with an `NSTextView`-based editor with
/// completion, pickers and file drop.)
public struct ComposerView: View {
    @Bindable var model: ComposerModel

    public init(model: ComposerModel) {
        self.model = model
    }

    public var body: some View {
        HStack(alignment: .bottom, spacing: 8) {
            TextField(
                model.busy ? "Queue a message" : "Message", text: $model.draft, axis: .vertical
            )
            .textFieldStyle(.roundedBorder)
            .lineLimit(1...8)
            .onSubmit(send)
            Button("Send", action: send)
                .disabled(!model.canSend)
                .keyboardShortcut(.return, modifiers: .command)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
    }

    private func send() {
        Task { try? await model.send() }
    }
}
