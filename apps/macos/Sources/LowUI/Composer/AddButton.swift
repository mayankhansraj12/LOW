import LowModels
import LowProtocol
import SwiftUI

/// The add button (5.17): `plus`, its menu "Mention a file  @", "Command  /", "Remember a
/// note in LOW.md  #". Its menu opens above, as the composer's menus do.
struct AddButton: View {
    let model: ComposerModel
    @State private var isOpen = false
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled

    static func menu(insert: @escaping @MainActor (ComposerInsert) -> Void) -> [MenuEntry] {
        ComposerInsert.allCases.map { what in
            .item(
                MenuItem(what.title, trailing: .value(what.rawValue), id: what.rawValue) {
                    insert(what)
                })
        }
    }

    var body: some View {
        Button {
            isOpen = true
        } label: {
            Interactive(isSelected: isOpen) { state in
                let side = IconButton.side(.regular, look: look)
                return LowIcon(.plus)
                    .frame(width: side, height: side)
                    .paint(
                        IconButton.appearance(state: state, isOn: isOpen), corner: Tokens.Radius.sm
                    )
                    .focusRing(state.isFocused, corner: Tokens.Radius.sm)
            }
        }
        .buttonStyle(PressReporting())
        .focusEffectDisabled()
        .activatesOnEnter { isOpen = true }
        .background {
            if isOpen {
                NativeMenuHost(
                    entries: AddButton.menu { [model] in model.insert($0) }, above: true, look: look
                ) { isOpen = false }
            }
        }
        .help(A11y.add)
        .accessibility(IconButton.descriptor(name: A11y.add, hasMenu: true, isEnabled: isEnabled))
    }
}
