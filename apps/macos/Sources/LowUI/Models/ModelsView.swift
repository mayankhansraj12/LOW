import LowModels
import LowProtocol
import SwiftUI

/// The model manager: installed, catalog, downloads, running. (Package S7.)
public struct ModelsView: View {
    let model: ModelsModel

    public init(model: ModelsModel) {
        self.model = model
    }

    public var body: some View {
        List(model.overview?.catalog ?? []) { entry in
            HStack {
                Text(entry.name)
                Spacer()
                Text(entry.fit.rawValue).foregroundStyle(.secondary)
            }
        }
        .task { try? await model.load() }
    }
}
