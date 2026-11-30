import LowModels
import SwiftUI

/// Review mode (ui-spec 4.5 and 6.1.5, plan-design-pass 1.13): the Review tab in place of
/// the chat, which `SessionScreen` hosts while `InspectorModel.reviewMode` is on. The
/// inspector is closed meanwhile and the transcript stays in the tree, hidden; the chat's
/// status line stays below. "‹ Chat" and Esc return.
///
/// The seam's form: its own header band and the Review tab's panel at the area's width,
/// side by side from `review_split_from`. REVIEW-MAC owns this file and gives it the file
/// rail (from `review_rail_from`), the split rules and the layout control of 1.13; the
/// initializer stays `ReviewModeView(model:)`.
public struct ReviewModeView: View {
    let model: InspectorModel
    @State private var width: CGFloat = 1000
    @Environment(\.look) private var look

    public init(model: InspectorModel) {
        self.model = model
    }

    public var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Tokens.Space.sp8) {
                LowButton(A11y.backToChat, variant: .ghost, size: .small, icon: .chevronLeft) {
                    model.setReviewMode(false)
                }
                Text(A11y.review)
                    .lowFont(.uiStrong)
                    .foregroundStyle(look.color(.textStrong))
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: Tokens.Space.sp8)
            }
            .padding(.horizontal, Tokens.Space.sp12)
            .frame(height: look.size.header)
            .overlay(alignment: .bottom) { CardDivider() }
            ChangesPanel(model: model, width: width, isReviewMode: true)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        }
        .background(look.color(.background))
        .background(WidthReader(width: $width))
        .onExitCommand { model.setReviewMode(false) }
        // The inspector, which loads the diffs, is closed while this shows.
        .onAppear { model.appeared() }
        .onDisappear { model.disappeared() }
    }
}
