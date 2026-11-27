import LowModels
import LowProtocol
import SwiftUI

/// Model, mode, phase and the context meter in one line. (Package S4 adds the meter
/// capsule, its popover, speeds and the elapsed time, shown only while busy.)
public struct StatusBarView: View {
    let model: StatusModel

    public init(model: StatusModel) {
        self.model = model
    }

    public var body: some View {
        if let status = model.status {
            HStack(spacing: 12) {
                Text(status.model)
                Text(status.mode.rawValue)
                Text(status.busy ? status.phaseLabel ?? status.phase.rawValue : "ready")
                Spacer()
                Text("\(status.meter.used) of \(status.meter.window) tokens")
            }
            .font(.caption)
            .foregroundStyle(.secondary)
            .padding(.horizontal, 16)
            .padding(.vertical, 6)
        }
    }
}
