import LowModels
import LowProtocol
import SwiftUI

/// "Earlier messages" (ui-spec 5.19): when the session has more cells than are loaded,
/// the transcript starts with a centred ghost button, "Show 100 earlier messages", and
/// "1,240 in all" in `small` `text_muted`.
struct EarlierButton: View {
    let model: TranscriptModel
    @Environment(\.look) private var look

    /// How many cells the next page brings: a page, or what is left.
    @MainActor static func count(_ model: TranscriptModel) -> Int {
        min(model.pageSize, model.firstIndex)
    }

    /// "Show 100 earlier messages".
    nonisolated static func title(_ count: Int) -> String {
        "Show \(TranscriptFormat.count(count)) earlier " + (count == 1 ? "message" : "messages")
    }

    /// "1,240 in all".
    nonisolated static func total(_ total: Int) -> String {
        "\(TranscriptFormat.count(total)) in all"
    }

    var body: some View {
        HStack(spacing: Tokens.Space.sp8) {
            LowButton(
                EarlierButton.title(EarlierButton.count(model)), variant: .ghost,
                isLoading: model.isLoadingEarlier
            ) {
                Task { try? await model.loadEarlier() }
            }
            .accessibilityValue(Text(EarlierButton.total(model.totalCells)))
            Text(EarlierButton.total(model.totalCells))
                .lowFont(.small, tabular: true)
                .foregroundStyle(look.color(.textMuted))
                .accessibilityHidden(true)
        }
        .frame(maxWidth: .infinity)
    }
}

/// The "Jump to latest" pill (5.25): 28 high, padding 0 12 0 8, radius `r.pill`, fill
/// `overlay`, 1 pt `border`, the `overlay` shadow; the `arrow_down` icon at 14, the glyph
/// of what waits, and a label in `small` at weight 500.
struct JumpPillButton: View {
    let pill: JumpPill
    let action: () -> Void
    @Environment(\.look) private var look

    /// The glyph before the label, and its colour.
    static func glyph(_ pill: JumpPill) -> (Glyph, ColorRole)? {
        switch pill {
        case .scrolledUp: nil
        case .newContent: (.dot, .accent)
        case .approval: (.diamondFilled, .warning)
        case .question: (.diamondDot, .warning)
        }
    }

    var body: some View {
        Button(action: action) {
            Interactive { state in
                HStack(spacing: Tokens.Space.sp6) {
                    LowIcon(.arrowDown, size: .small)
                    if let (glyph, role) = JumpPillButton.glyph(pill) {
                        LowGlyph(glyph).foregroundStyle(look.color(role))
                    }
                    Text(pill.label)
                        .lowFont(.small, weight: .medium)
                        .lineLimit(1)
                }
                .foregroundStyle(look.color(.text))
                .padding(.leading, Tokens.Space.sp8)
                .padding(.trailing, Tokens.Space.sp12)
                .frame(height: look.scaled(28))
                .background {
                    if state.isPressed {
                        Capsule().fill(look.layer(.pressed))
                    } else if state.isHovered {
                        Capsule().fill(look.layer(.hover))
                    }
                }
                .floatingSurface(.overlay, corner: Tokens.Radius.pill)
                .focusRing(state.isFocused, corner: Tokens.Radius.pill)
            }
        }
        .buttonStyle(PressReporting())
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .accessibility(TranscriptA11y.pill(pill))
    }
}
