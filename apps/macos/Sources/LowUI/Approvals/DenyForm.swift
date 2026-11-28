import LowModels
import SwiftUI

/// The deny form (5.21), in place of a card's actions: a text field that fills the row,
/// then "Deny" (secondary, the default: Enter in the field) and "Cancel" (ghost).
struct DenyForm: View {
    let model: ApprovalsModel
    /// "What should LOW do instead? Optional.", or for a plan "What should change?".
    let placeholder: String
    @FocusState private var fieldFocused: Bool
    @State private var isHovered = false
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        @Bindable var model = model
        let answering = model.answering != nil
        HStack(spacing: Tokens.Space.sp8) {
            FieldBox(
                size: .small,
                state: ControlState(
                    isHovered: isHovered, isFocused: fieldFocused,
                    isEnabled: isEnabled && !answering)
            ) {
                TextField("", text: $model.denyNote)
                    .textFieldStyle(.plain)
                    .lowFont(.ui)
                    .foregroundStyle(look.color(.text))
                    .tint(look.color(.accent))
                    .focused($fieldFocused)
                    .focusEffectDisabled()
                    .onSubmit { model.submitDeny() }
                    .onExitCommand { model.perform(.cancelDeny) }
                    .background(alignment: .leading) {
                        if model.denyNote.isEmpty {
                            Text(placeholder)
                                .lowFont(.ui)
                                .lineLimit(1)
                                .foregroundStyle(look.color(.textMuted))
                                .allowsHitTesting(false)
                                .accessibilityHidden(true)
                        }
                    }
                    .accessibility(FieldLook.descriptor(placeholder, value: model.denyNote))
            }
            .onHover { isHovered = $0 }
            .frame(maxWidth: .infinity)
            LowButton(
                A11y.deny, isLoading: isDenying(model.answering)
            ) { model.submitDeny() }
            .disabled(answering && !isDenying(model.answering))
            LowButton("Cancel", variant: .ghost) { model.perform(.cancelDeny) }
                .disabled(answering)
        }
        .onAppear { if model.denyFocusesField { fieldFocused = true } }
        .onChange(of: model.denyFieldFocus) { fieldFocused = true }
    }

    private func isDenying(_ action: ApprovalAction?) -> Bool {
        if case .deny? = action { return true }
        return false
    }
}
