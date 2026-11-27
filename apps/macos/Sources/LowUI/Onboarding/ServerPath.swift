import LowModels
import LowProtocol
import SwiftUI

/// "A server I already run" (ui-spec 6.3): preset chips that fill the address; the address
/// and an optional key; "Detect" and its result; the server's models as radio rows, or a
/// field for the model's name; and the context window.
struct ServerPathView: View {
    @Bindable var model: OnboardingModel.ServerPath
    let submit: () -> Void
    @Environment(\.look) private var look

    static let keyPlaceholder = "Only if the server needs one"
    static let contextHelp = "Used when the server does not report it."

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp16) {
            presets
            HStack(alignment: .top, spacing: Tokens.Space.sp12) {
                LowField(
                    OnboardingNames.addressField,
                    text: Binding(get: { model.address }, set: { model.setAddress($0) }),
                    onSubmit: { Task { await model.detect() } })
                SecretField(
                    OnboardingNames.keyField,
                    text: Binding(get: { model.key.text }, set: { model.setKey($0) }),
                    placeholder: ServerPathView.keyPlaceholder, onSubmit: submit
                )
                .frame(width: OnboardingMetrics.serverKeyColumn)
            }
            detect
            models
            // The field is 160 wide; its help runs the width of the column.
            VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                NumberField(
                    "Context window", value: $model.contextWindow,
                    range: OnboardingModel.ServerPath.contextWindowRange, unit: "tokens",
                    onSubmit: submit
                )
                .frame(width: OnboardingMetrics.contextField, alignment: .leading)
                Text(ServerPathView.contextHelp)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
            }
        }
    }

    private var presets: some View {
        HStack(spacing: Tokens.Space.sp8) {
            ForEach(OnboardingModel.ServerPath.Preset.allCases) { preset in
                Chip.preset(preset.label, isSelected: preset == model.preset) {
                    model.choose(preset)
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(OnboardingNames.server)
    }

    private var detect: some View {
        HStack(spacing: Tokens.Space.sp8) {
            LowButton("Detect", isLoading: model.detection == .detecting) {
                Task { await model.detect() }
            }
            .disabled(!model.canDetect && model.detection != .detecting)
            if let text = model.detectionText {
                ResultLine(text: text, tone: model.detection == .found ? .good : .bad)
            }
        }
    }

    @ViewBuilder private var models: some View {
        switch model.detection {
        case .found:
            Card {
                ForEach(Array(model.models.enumerated()), id: \.offset) { index, listed in
                    if index > 0 { CardDivider() }
                    let on = listed.id == model.model
                    ListRow(isSelected: on, action: { model.chooseModel(listed.id) }) {
                        Radio(isOn: on)
                        Text(listed.id)
                            .lowFont(.code)
                            .foregroundStyle(look.color(.text))
                            .lineLimit(1)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        if let detail = listed.detail {
                            Text(detail)
                                .lowFont(.ui, tabular: true)
                                .foregroundStyle(look.color(.textMuted))
                        }
                    }
                    .accessibility(
                        A11yDescriptor(
                            .radio, listed.id, value: listed.detail ?? "",
                            state: on ? .checked : []))
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityLabel(A11y.model)
        case .empty:
            LowField(
                A11y.model,
                text: Binding(get: { model.typedModel }, set: { model.setTypedModel($0) }),
                onSubmit: submit)
        case .idle, .detecting, .failed:
            EmptyView()
        }
    }
}
