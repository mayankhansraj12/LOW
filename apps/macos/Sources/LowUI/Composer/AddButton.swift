import LowModels
import LowProtocol
import SwiftUI
import UniformTypeIdentifiers

/// The add button (5.17): `plus`, its menu "Mention a file  @", "Command  /", "Remember a
/// note in LOW.md  #", and with a model that reads images "Attach an image…" (F5-07). Its
/// menu opens above, as the composer's menus do.
struct AddButton: View {
    let model: ComposerModel
    @State private var isOpen = false
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled

    /// "Attach an image…".
    static let attachImage = A11y.attachAnImage + "…"

    static func menu(
        insert: @escaping @MainActor (ComposerInsert) -> Void,
        attachImage: (@MainActor () -> Void)? = nil
    ) -> [MenuEntry] {
        var entries: [MenuEntry] = ComposerInsert.allCases.map { what in
            .item(
                MenuItem(what.title, trailing: .value(what.rawValue), id: what.rawValue) {
                    insert(what)
                })
        }
        if let attachImage {
            entries.append(
                .item(
                    MenuItem(
                        AddButton.attachImage, icon: .image, trailing: .keycap(.attachImage),
                        id: "image", action: attachImage)))
        }
        return entries
    }

    /// The open panel for "Attach an image…": PNG and JPEG files, several at once.
    @MainActor static func pickImages(into model: ComposerModel) {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.png, .jpeg]
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        panel.prompt = "Attach"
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
                        attachImage: model.vision
                            ? { [model] in AddButton.pickImages(into: model) } : nil),
                    above: true, look: look
                ) { isOpen = false }
            }
        }
        .help(A11y.add)
        .accessibility(IconButton.descriptor(name: A11y.add, hasMenu: true, isEnabled: isEnabled))
    }
}
