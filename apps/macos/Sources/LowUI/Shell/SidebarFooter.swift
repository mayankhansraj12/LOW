import LowModels
import LowProtocol
import SwiftUI

/// Running jobs under the sidebar: downloads with their progress. (Package S7.)
public struct SidebarFooter: View {
    let model: JobsModel

    public init(model: JobsModel) {
        self.model = model
    }

    public var body: some View {
        let running = model.running
        if !running.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                ForEach(running) { job in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(job.title).font(.caption).lineLimit(1)
                        if let fraction = job.fraction {
                            ProgressView(value: fraction)
                        } else {
                            ProgressView().controlSize(.small)
                        }
                    }
                }
            }
            .padding(10)
        }
    }
}
