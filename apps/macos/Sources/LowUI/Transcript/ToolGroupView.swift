import LowModels
import LowProtocol
import SwiftUI

/// Read-only steps folded into one row (5.20): "explored 4 files, 2 searches" with the
/// tokens they added and, for a local model, the time to read them. While its newest step
/// runs, the spinner glyph, that step's title and "step 3"; the row never changes height
/// as it grows. Open, the steps are listed under it, indented 24, each a tool row.
struct ToolGroupView: View {
    let model: TranscriptModel
    let group: ToolGroup
    @Environment(\.look) private var look

    /// The steps are indented under the row (5.20).
    static let indent: CGFloat = 24

    var body: some View {
        let first = group.cells.lowerBound
        let open = model.isOpen(group: first)
        let newest = model.cell(at: group.cells.upperBound - 1)
        VStack(alignment: .leading, spacing: 0) {
            TranscriptDisclosureRow(
                TranscriptA11y.group(group, isOpen: open), height: look.size.toolRow,
                action: { model.toggle(group: first) }
            ) {
                ToolLine(
                    verb: ToolGroup.verb,
                    argument: group.argument(newestTitle: newest?.title ?? ""),
                    state: group.running ? .running : .done,
                    details: group.details(readTps: model.readTps), hasOutput: true,
                    isOpen: open)
            }
            if open {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(group.cells, id: \.self) { index in
                        if let cell = model.cell(at: index) {
                            ToolCellView(model: model, cell: cell)
                        }
                    }
                }
                .padding(.leading, ToolGroupView.indent)
                .transition(.reveal)
            }
        }
    }
}
