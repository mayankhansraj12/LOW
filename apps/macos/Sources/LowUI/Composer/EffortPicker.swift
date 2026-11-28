import LowModels
import LowProtocol
import SwiftUI

/// The effort picker (5.17): "Effort: medium"; Default and the levels the model accepts
/// (all of Off, Low, Medium, High, Extra high and Max while that is unknown); under them
/// what a change costs, since it starts a new context epoch. The composer leaves it out for
/// a model without a reasoning control.
struct EffortPicker: View {
    let model: ComposerModel

    static func menu(
        current: ReasoningLevel?, price: String,
        choices: [ReasoningLevel?] = ComposerEfforts.choices,
        choose: @escaping @MainActor (ReasoningLevel?) -> Void
    ) -> [MenuEntry] {
        choices.map { level in
            .item(
                MenuItem(
                    ComposerEfforts.name(level), isCurrent: level == current,
                    id: level?.rawValue ?? "default"
                ) { choose(level) })
        } + [.note(price)]
    }

    var body: some View {
        LowPicker(
            ComposerEfforts.label(model.reasoning), name: A11y.reasoningEffort, kind: .inline,
            opensAbove: true, openRequest: model.effortPickerRequest,
            menu: EffortPicker.menu(
                current: model.reasoning, price: model.effortPrice,
                choices: model.effortChoices ?? []
            ) { [model] in model.setReasoning($0) })
    }
}
