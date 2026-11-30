import LowModels
import LowProtocol
import SwiftUI

/// The mode picker (5.17): the `shield` icon and the permission mode as a neutral chip,
/// with a state dot on the shield (`ComposerModes.dot`, in `LowPicker`'s mark slot), never
/// a coloured word. Each item
/// carries its description on two lines at most (D2-14, bug 21); the modes are the
/// session's `Status.modes` (Auto only when allowed); Allow everything is listed last under
/// a separator and goes through its confirmation (3.1.3); the last line says Shift+Tab
/// cycles.
struct ModePicker: View {
    let model: ComposerModel
    @Environment(\.look) private var look

    /// The label's tone: neutral for every mode; the dot says the state (5.17).
    static func tone(_ mode: PermissionMode) -> LabelTone { .normal }

    /// The menu's width (`layout.picker_w`, D2-14): its descriptions wrap to two lines
    /// rather than widen it.
    static let menuWidth = Tokens.Layout.pickerW

    static func menu(
        current: PermissionMode, autoAllowed: Bool, offered: [PermissionMode] = [],
        choose: @escaping @MainActor (PermissionMode) -> Void
    )
        -> [MenuEntry]
    {
        let modes = ComposerModes.choices(autoAllowed: autoAllowed, offered: offered)
        func item(_ mode: PermissionMode) -> MenuEntry {
            .item(
                MenuItem(
                    ComposerModes.label(mode), detail: ComposerModes.aboutLines(mode),
                    isCurrent: mode == current, id: mode.rawValue
                ) { choose(mode) })
        }
        var entries = modes.filter { $0 != .allowAll }.map(item)
        if modes.contains(.allowAll) {
            entries += [.separator, item(.allowAll)]
        }
        return entries + [.note(ComposerModes.footnote)]
    }

    var body: some View {
        let mode = model.mode
        LowPicker(
            ComposerModes.label(mode), name: A11y.permissionMode, icon: .shield,
            tone: ModePicker.tone(mode), kind: .inline, opensAbove: true,
            mark: ComposerModes.dot(mode).map { AnyView(ModeDotView(dot: $0)) },
            menuWidth: ModePicker.menuWidth,
            menu: ModePicker.menu(
                current: mode, autoAllowed: model.autoAllowed,
                offered: model.status?.modes ?? []
            ) { [model] chosen in
                if chosen == .allowAll {
                    // Through the dialog the first time in a project (6.15).
                    model.onIntent?(.allowEverything)
                } else {
                    model.setMode(chosen)
                }
            }
        )
        .animation(look.animation(.fast), value: mode)
    }
}

/// A mode's state dot, 6 across: filled in `accent` or `warning`, or a `warning` ring.
struct ModeDotView: View {
    let dot: ModeDot
    @Environment(\.look) private var look

    static let side: CGFloat = 6

    var body: some View {
        Group {
            switch dot {
            case .accent: Circle().fill(look.color(.accent))
            case .warning: Circle().fill(look.color(.warning))
            case .hollowWarning:
                Circle().strokeBorder(look.color(.warning), lineWidth: Tokens.Stroke.focus * 0.75)
            }
        }
        .frame(width: ModeDotView.side, height: ModeDotView.side)
        .accessibilityHidden(true)
    }
}
