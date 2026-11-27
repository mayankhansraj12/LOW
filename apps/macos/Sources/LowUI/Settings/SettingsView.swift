import LowModels
import LowProtocol
import SwiftUI

/// The Settings window. (Package S6.)
public struct SettingsView: View {
    let model: SettingsModel

    public init(model: SettingsModel) {
        self.model = model
    }

    public var body: some View {
        Form {
            if let settings = model.settings {
                LabeledContent("Configuration", value: settings.file)
            } else {
                Text("Settings are not built yet.")
            }
        }
        .padding()
        .frame(width: 460)
    }
}
