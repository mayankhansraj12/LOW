import LowModels
import SwiftUI

/// "Using ChatGPT plan · Manage usage" beside the model picker while the session's model
/// uses a ChatGPT plan (OpenAI's UI guidelines, plan 3.7): the words in `small`
/// `text_muted`, and "Manage usage" as a link to ChatGPT's usage settings. Not named
/// "Plan": `PlanStrip` is plan mode. Where the row is narrow only the link stays.
struct ChatGPTPlanBadge: View {
    let open: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Tokens.Space.sp4) {
                Text(SignIn.badge)
                Text("·")
                link
            }
            link
        }
        .lowFont(.small)
        .foregroundStyle(look.color(.textMuted))
        .lineLimit(1)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(SignIn.badge))
    }

    private var link: some View {
        Button(action: open) {
            Text(SignIn.manageUsage).underline()
        }
        .buttonStyle(.plain)
        .fixedSize()
        .accessibility(A11yDescriptor(.button, SignIn.manageUsage))
    }
}
