import LowModels
import LowProtocol
import SwiftUI

/// The model picker (5.17): an icon for where the model runs and its name without the
/// provider. The menu lists every model to choose (`models.list`) under the host's
/// headings: the local models with their state or fit at the right, each signed-in
/// ChatGPT account's plan models ("ChatGPT plan · ada@example.com"), the providers with a
/// key, the servers; then "Manage models". Choosing one moves the session to it; a local
/// one says what that costs ("Re-reads 18K tokens · about 2.5 min").
struct ModelPicker: View {
    let model: ComposerModel

    static func icon(_ place: ModelPlace) -> Icon {
        switch place {
        case .computer: .chip
        case .cloud: .cloud
        case .server: .server
        }
    }

    static let manage = "Manage models"

    /// The menu of `sections`, then a separator and "Manage models".
    static func menu(
        _ sections: [ComposerModelSection], choose: @escaping @MainActor (String) -> Void,
        manage: @escaping @MainActor () -> Void
    ) -> [MenuEntry] {
        var entries: [MenuEntry] = []
        for section in sections {
            entries.append(.head(section.title))
            for item in section.items {
                entries.append(
                    .item(
                        MenuItem(
                            item.name, detail: item.price, isCurrent: item.isCurrent,
                            trailing: item.state.map { .value($0) }, id: item.model
                        ) { choose(item.model) }))
            }
        }
        if !entries.isEmpty { entries.append(.separator) }
        return entries + [.item(MenuItem(ModelPicker.manage, id: "manage") { manage() })]
    }

    var body: some View {
        LowPicker(
            ModelPlace.name(model.model), name: A11y.model, icon: ModelPicker.icon(model.place),
            kind: .inline, opensAbove: true, openRequest: model.modelPickerRequest,
            menu: ModelPicker.menu(
                model.modelSections, choose: { [model] in model.chooseModel($0) },
                manage: { [model] in model.manageModels() }))
    }
}
