import LowModels
import LowProtocol
import SwiftUI

/// The Usage screen (ui-spec 6.13). A seam: the MAC lane draws the page; until then it is
/// the empty state, with Esc going back to the sessions.
struct UsageView: View {
    let model: UsageModel
    let onExit: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        VStack(spacing: 8) {
            Spacer()
            LowIcon(.usage).foregroundStyle(look.color(.textMuted))
            Text("No usage yet").lowFont(.subheading).foregroundStyle(look.color(.text))
            Text("The tokens and cost of every request appear here.")
                .lowFont(.small).foregroundStyle(look.color(.textMuted))
            Spacer()
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(A11y.usage)
        .onExitCommand(perform: onExit)
    }
}
