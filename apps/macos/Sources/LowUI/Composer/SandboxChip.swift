import LowModels
import SwiftUI

/// Beside the mode picker, in every mode: how the session runs its commands ("sandbox on",
/// "sandbox off") in `small` text, `text_muted`, the warning colour only when commands are
/// refused or there is no sandbox here; on hover what that means. The Mac window is never
/// narrower than the compact breakpoint, so the chip is always there; where the row is
/// short of room its words give way first.
struct SandboxChip: View {
    let chip: SessionSandboxWords.Chip
    let tip: String
    @Environment(\.look) private var look

    var body: some View {
        Text(chip.text)
            .lowFont(.small)
            .foregroundStyle(look.color(chip.warn ? .warning : .textMuted))
            .lineLimit(1)
            .truncationMode(.tail)
            .layoutPriority(-1)
            .padding(.horizontal, Tokens.Space.sp6)
            .help(tip)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text(chip.text))
            .accessibilityHint(Text(tip))
    }
}
