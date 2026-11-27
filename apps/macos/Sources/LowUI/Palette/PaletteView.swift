import LowModels
import LowProtocol
import SwiftUI

/// The Cmd+K command palette. (Package S9.)
public struct PaletteView: View {
    @Bindable var model: PaletteModel

    public init(model: PaletteModel) {
        self.model = model
    }

    public var body: some View {
        TextField("Search actions, sessions and commands", text: $model.query)
            .textFieldStyle(.roundedBorder)
            .padding()
            .frame(width: 520)
    }
}
