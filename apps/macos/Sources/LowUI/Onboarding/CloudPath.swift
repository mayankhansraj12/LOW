import LowModels
import LowProtocol
import SwiftUI

/// "Cloud API key" (ui-spec 6.3): the providers as radio rows; the key (or the key found
/// already) with "Test" and its result beside it; the model picker, enabled after a test
/// that passed; and where to get a key.
struct CloudPathView: View {
    let model: OnboardingModel.CloudPath
    let submit: () -> Void
    @Environment(\.look) private var look

    static let help = "Stored in the system keychain. Never written to config.toml."

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp16) {
            providers
            key
            picker
            ExternalLink(title: "Where do I get a key?") { model.openKeyPage() }
        }
    }

    private var providers: some View {
        Card {
            ForEach(Array(OnboardingModel.CloudPath.Provider.allCases.enumerated()), id: \.offset) {
                index, provider in
                if index > 0 { CardDivider() }
                let on = provider == model.provider
                ListRow(isSelected: on, action: { model.choose(provider) }) {
                    Radio(isOn: on)
                    Text(provider.title)
                        .lowFont(.uiMedium)
                        .foregroundStyle(look.color(.text))
                        .frame(width: OnboardingMetrics.nameColumn, alignment: .leading)
                    Text(provider.detail)
                        .lowFont(.ui)
                        .foregroundStyle(look.color(.textMuted))
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .accessibility(
                    A11yDescriptor(
                        .radio, provider.title, value: provider.detail, state: on ? .checked : [])
                )
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(OnboardingNames.provider)
    }

    @ViewBuilder private var key: some View {
        if let saved = model.savedKeyText {
            VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                FieldLabel(text: OnboardingNames.keyField)
                HStack(spacing: Tokens.Space.sp8) {
                    HStack(spacing: Tokens.Space.sp6) {
                        LowIcon(.key, size: .small).foregroundStyle(look.color(.textMuted))
                        Text(saved).lowFont(.ui).foregroundStyle(look.color(.text))
                    }
                    .accessibilityElement(children: .combine)
                    LowButton("Use a different key", variant: .ghost) { model.useDifferentKey() }
                    Spacer(minLength: 0)
                    test
                }
                .frame(minHeight: look.size.input)
            }
        } else {
            VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                HStack(alignment: .bottom, spacing: Tokens.Space.sp8) {
                    SecretField(
                        OnboardingNames.keyField,
                        text: Binding(get: { model.key.text }, set: { model.setKey($0) }),
                        onSubmit: submit)
                    test.frame(height: look.size.input)
                }
                Text(CloudPathView.help).lowFont(.small).foregroundStyle(look.color(.textMuted))
            }
        }
    }

    /// "Test" and its result: nothing yet, the spinner and "Testing", `check` and "Key
    /// works · 14 models", or the provider's answer in `error`.
    private var test: some View {
        HStack(spacing: Tokens.Space.sp8) {
            LowButton("Test", size: .large) {
                Task { await model.test() }
            }
            .disabled(!model.canTest)
            if let text = model.checkText {
                ResultLine(text: text, tone: tone)
                    .frame(maxWidth: Tokens.Layout.popoverW, alignment: .leading)
            }
        }
    }

    private var tone: ResultLine.Tone {
        switch model.check {
        case .idle, .testing: .working
        case .works: model.listing ? .working : .good
        case .failed: .bad
        }
    }

    private var picker: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
            FieldLabel(text: A11y.model)
            LowPicker(
                model.model ?? "", name: A11y.model, kind: .field,
                menu: model.models.map { listed in
                    .item(
                        MenuItem(
                            listed.id, detail: listed.detail ?? listed.name,
                            isCurrent: listed.id == model.model
                        ) { model.chooseModel(listed.id) })
                }
            )
            .frame(width: OnboardingMetrics.modelPicker)
            .disabled(!model.canChooseModel)
            if let error = model.listError {
                ErrorLine(text: error)
            }
        }
    }
}
