import LowModels
import LowProtocol
import SwiftUI

/// "Cloud" (ui-spec 6.3): the providers as radio rows; the key (or the key found already)
/// with "Test" and its result beside it; the model picker, enabled after a test that
/// passed; and where to get a key. ChatGPT has the "Use your ChatGPT plan" card in place of
/// the key: "Continue with ChatGPT", the wait for the browser with Cancel, then who is
/// signed in.
struct CloudPathView: View {
    let model: OnboardingModel.CloudPath

    /// The model picker's placeholder while nothing is chosen (bug 6).
    @MainActor static func placeholder(_ model: OnboardingModel.CloudPath) -> String {
        OnboardingFormat.pickerPlaceholder(canChoose: model.canChooseModel)
    }
    let submit: () -> Void
    @Environment(\.look) private var look

    /// The help under the key field, naming the store the key goes to.
    @MainActor static func help(_ model: OnboardingModel.CloudPath) -> String {
        SettingsCatalog.keyHelp(fileStore: model.fileStore)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp16) {
            providers
            if model.provider.signsIn {
                ChatGPTCard(model: model)
            } else {
                key
            }
            picker
            if model.provider.keyPage != nil {
                ExternalLink(title: "Where do I get a key?") { model.openKeyPage() }
            }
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
                Text(CloudPathView.help(model)).lowFont(.small).foregroundStyle(
                    look.color(.textMuted))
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
            // The name a provider gives its model (ChatGPT's display name), else its id.
            let chosen = model.models.first { $0.id == model.model }
            LowPicker(
                chosen?.name ?? model.model ?? "", name: A11y.model, kind: .field,
                placeholder: CloudPathView.placeholder(model),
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

/// "Use your ChatGPT plan" (OpenAI's UI guidelines, plan 3.7): the card's title and body,
/// then "Continue with ChatGPT" (text only until the approved mark exists); while the
/// browser is open, the host's note with Cancel and "Open the page again"; then who is
/// signed in, or why the sign-in failed with "Register again".
struct ChatGPTCard: View {
    let model: OnboardingModel.CloudPath
    @Environment(\.look) private var look

    var body: some View {
        Card(padded: true) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
                VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
                    Text(SignIn.cardTitle)
                        .lowFont(.uiMedium)
                        .foregroundStyle(look.color(.text))
                    Text(SignIn.cardBody)
                        .lowFont(.ui)
                        .foregroundStyle(look.color(.textMuted))
                        .fixedSize(horizontal: false, vertical: true)
                }
                state
            }
        }
        .chatGPTWelcome(isShown: model.welcome) { model.dismissWelcome() }
    }

    @ViewBuilder private var state: some View {
        if model.isSigningIn {
            HStack(spacing: Tokens.Space.sp8) {
                ResultLine(text: SignIn.waiting, tone: .working)
                Spacer(minLength: 0)
                LowButton(SignIn.openAgain, variant: .ghost) { model.reopenSignInPage() }
                LowButton("Cancel") { model.cancelSignIn() }
            }
        } else {
            if let text = model.accountText {
                ResultLine(text: text, tone: model.passed ? .good : .bad)
            }
            if let error = model.signInError {
                ErrorLine(text: error)
            }
            buttons
        }
    }

    /// "Continue with ChatGPT" until an account allows plan use; after a failure, "Register
    /// again"; for an account without plan use, "Enable ChatGPT plan usage".
    @ViewBuilder private var buttons: some View {
        let planOff = model.account?.state == .signedIn && !model.passed
        HStack(spacing: Tokens.Space.sp8) {
            if planOff {
                LowButton(SignIn.enablePlanUse, variant: .primary, size: .large) {
                    Task { await model.startSignIn(consent: true) }
                }
            } else if !model.passed {
                LowButton(SignIn.button, variant: .primary, size: .large) {
                    Task { await model.startSignIn() }
                }
            }
            if model.signInError != nil {
                LowButton(SignIn.registerAgain, variant: .ghost) {
                    Task { await model.startSignIn(fresh: true) }
                }
            }
        }
        .disabled(!model.canSignIn)
    }
}
