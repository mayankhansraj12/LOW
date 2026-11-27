import LowModels
import SwiftUI

/// Step 2 (ui-spec 6.3): "Where should the model run?", three radio cards in one row (or
/// stacked below 720 of width), and under them the detail of the chosen card.
struct ModelStep: View {
    let model: OnboardingModel
    let isNarrow: Bool

    static let title = "Where should the model run?"
    static let line = "You can change this later in Settings."

    var body: some View {
        OnboardingColumn {
            StepHead(title: ModelStep.title, line: ModelStep.line)
            RadioCardGroup(
                OnboardingNames.source,
                selection: Binding(get: { model.source }, set: { model.choose($0) }),
                options: OnboardingModel.Source.allCases.map {
                    .init($0, $0.title, detail: $0.detail, icon: OnboardingLook.icon($0))
                },
                layout: isNarrow ? .stack : .row
            )
            .padding(.bottom, Tokens.Space.sp4)
            .disabled(model.isSaving)
            Group {
                switch model.source {
                case .local:
                    LocalPathView(model: model.local, submit: submit)
                case .cloud:
                    CloudPathView(model: model.cloud, submit: submit)
                case .server:
                    ServerPathView(model: model.server, submit: submit)
                }
            }
            // Nothing changes under Continue while it saves.
            .disabled(model.isSaving)
            if let error = model.error {
                ErrorLine(text: error)
            }
        }
    }

    /// Enter in a field presses the main button.
    private func submit() {
        Task { await model.primary() }
    }
}
