import LowModels
import SwiftUI

/// Step 1 (ui-spec 6.3), centred in the window below the band: the lockup, its mark 40
/// wide in `text_strong`, "Welcome to LOW" in `display`, two lines in `body` `text_muted`, a card of three rows (what LOW
/// does, how it asks, the privacy line) and a large primary "Get started". No bottom band.
struct WelcomeStep: View {
    let model: OnboardingModel
    @Environment(\.look) private var look

    static let title = "Welcome to LOW"
    static let lead =
        "An agent that reads, edits and runs code in your project.\nBuilt for ordinary computers."
    static let points: [(Icon, String)] = [
        (.laptop, "Runs models on this computer, or in the cloud with your own key"),
        (.shield, "Asks before it edits files or runs commands"),
        (.eyeOff, "No telemetry. Requests go only to the providers you set up."),
    ]

    var body: some View {
        // Centred when it fits; scrolling when the window is short or the text large.
        ViewThatFits(in: .vertical) {
            column.frame(maxWidth: .infinity, maxHeight: .infinity)
            ScrollView(.vertical) { column }
        }
    }

    private var column: some View {
        let mark = look.scaled(OnboardingMetrics.welcomeMark)
        return OnboardingColumn(spacing: 0) {
            // The mark's first bar starts 2.25 into its grid of 16; the mockup pulls it
            // left by as much, so the bar lines up with the title.
            // The brand is ink and paper: the lockup in `text_strong`, its mark 40 wide
            // (D2-12).
            let size = BrandLockup.size(markWidth: mark)
            BrandLockupView(light: .rest)
                .frame(width: size.width, height: size.height)
                .accessibilityHidden(true)
            Text(WelcomeStep.title)
                .lowFont(.display)
                .foregroundStyle(look.color(.textStrong))
                .accessibilityAddTraits(.isHeader)
                .padding(.top, Tokens.Space.sp16)
            Text(WelcomeStep.lead)
                .lowFont(.body)
                .foregroundStyle(look.color(.textMuted))
                .fixedSize(horizontal: false, vertical: true)
                .padding(.top, Tokens.Space.sp8)
            Card {
                ForEach(Array(WelcomeStep.points.enumerated()), id: \.offset) { index, point in
                    if index > 0 { CardDivider() }
                    ListRow {
                        LowIcon(point.0).foregroundStyle(look.color(.textMuted))
                        Text(point.1)
                            .lowFont(.ui)
                            .foregroundStyle(look.color(.text))
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            }
            .padding(.vertical, Tokens.Space.sp24)
            LowButton(model.primaryTitle, variant: .primary, size: .large) {
                model.getStarted()
            }
            .keyboardShortcut(.defaultAction)
        }
        .padding(.vertical, Tokens.Space.sp32)
    }
}
