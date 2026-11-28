import LowModels
import LowProtocol
import SwiftUI

/// The model picker (5.17): an icon for where the model runs and its name without the
/// provider. The groups "On this computer" (each installed model with "Ready", "Stopped"
/// or its fit), "Cloud" and "Servers", then "Manage models". In a session with turns, each
/// other model starts a new session, and says so.
struct ModelPicker: View {
    let model: ComposerModel

    static func icon(_ place: ModelPlace) -> Icon {
        switch place {
        case .computer: .chip
        case .cloud: .cloud
        case .server: .server
        }
    }

    /// The menu. Only the installed models are known to the app (`models.overview`); the
    /// cloud and server groups list the current model when it is one of theirs, until the
    /// host can list the models to choose (proposed `models.list`).
    static func menu(
        current: String, place: ModelPlace, local: [ComposerLocalModel], hasTurns: Bool,
        choose: @escaping @MainActor (String) -> Void, manage: @escaping @MainActor () -> Void
    ) -> [MenuEntry] {
        func item(_ model: String, _ name: String, state: String?) -> MenuEntry {
            let isCurrent = model == current
            return .item(
                MenuItem(
                    name, detail: hasTurns && !isCurrent ? "Starts a new session" : nil,
                    isCurrent: isCurrent, trailing: state.map { .value($0) }, id: model
                ) { choose(model) })
        }
        var entries: [MenuEntry] = []
        var computer = local.map { item($0.model, $0.name, state: $0.state) }
        if place == .computer && !local.contains(where: { $0.model == current }) {
            computer.insert(item(current, ModelPlace.name(current), state: nil), at: 0)
        }
        if !computer.isEmpty { entries += [.head("On this computer")] + computer }
        if place == .cloud {
            entries += [.head("Cloud"), item(current, ModelPlace.name(current), state: nil)]
        }
        if place == .server {
            entries += [.head("Servers"), item(current, ModelPlace.name(current), state: nil)]
        }
        return entries + [.separator, .item(MenuItem("Manage models", id: "manage") { manage() })]
    }

    var body: some View {
        LowPicker(
            ModelPlace.name(model.model), name: A11y.model, icon: ModelPicker.icon(model.place),
            kind: .inline, opensAbove: true, openRequest: model.modelPickerRequest,
            menu: ModelPicker.menu(
                current: model.model, place: model.place, local: model.localModels,
                hasTurns: model.hasTurns, choose: { [model] in model.chooseModel($0) },
                manage: { [model] in model.manageModels() }))
    }
}
