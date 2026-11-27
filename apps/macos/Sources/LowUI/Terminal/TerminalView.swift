import LowModels
import LowProtocol
import SwiftUI

/// The terminal interface, drawn by the host. (Package S8 replaces this with
/// `TerminalGridView`, an `NSView` that paints runs with Core Text and takes key input.)
public struct TerminalView: View {
    let model: TerminalModel

    public init(model: TerminalModel) {
        self.model = model
    }

    public var body: some View {
        ScrollView([.horizontal, .vertical]) {
            Text(model.isOpen ? model.text : "The terminal view is not open.")
                .font(.system(.body, design: .monospaced))
                .textSelection(.enabled)
                .padding(8)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
    }
}
