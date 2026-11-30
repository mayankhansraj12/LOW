import LowModels
import LowProtocol
import SwiftUI

/// The add button (5.17, plan-attachments 7.2): `plus`, its menu 260 wide: "Attach
/// files…" first with the `paperclip` icon and its keycap, offered with every model, a
/// separator, then "Mention a file  @", "Command  /", "Remember a note in LOW.md  #". Its
/// menu opens above, as the composer's menus do.
struct AddButton: View {
    let model: ComposerModel
    @State private var isOpen = false
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled

    /// "Attach files…".
    static let attachFiles = A11y.attachFiles + "…"

    static func menu(
        insert: @escaping @MainActor (ComposerInsert) -> Void,
        attach: @escaping @MainActor () -> Void
    ) -> [MenuEntry] {
        let inserts: [MenuEntry] = ComposerInsert.allCases.map { what in
            .item(
                MenuItem(what.title, trailing: .value(what.rawValue), id: what.rawValue) {
                    insert(what)
                })
        }
        return [
            .item(
                MenuItem(
                    AddButton.attachFiles, icon: .paperclip, trailing: .keycap(.attachFiles),
                    id: "attach", action: attach)),
            .separator,
        ] + inserts
    }

    /// The open panel of "Attach files…" (plan 7.2): several files, no folders and no type
    /// restriction, since LOW decides by content. What it picks is always attached, also a
    /// text file inside the project: that is how a snapshot is sent instead of a mention.
    @MainActor static func pickFiles(into model: ComposerModel) {
        let panel = NSOpenPanel()
        panel.title = ComposerFiles.pickerTitle
        panel.prompt = ComposerFiles.pickerButton
        panel.message = ComposerFiles.pickerMessage
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        panel.canChooseFiles = true
        guard panel.runModal() == .OK else { return }
        model.attach(panel.urls)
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
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter { isOpen = true }
        .background {
            if isOpen {
                NativeMenuHost(
                    entries: AddButton.menu(
                        insert: { [model] in model.insert($0) },
                        attach: { [model] in AddButton.pickFiles(into: model) }),
                    above: true, look: look
                ) { isOpen = false }
            }
        }
        .help(ComposerFiles.addTooltip)
        .accessibility(IconButton.descriptor(name: A11y.add, hasMenu: true, isEnabled: isEnabled))
    }
}
