import LowModels
import LowProtocol
import SwiftUI

/// The mode picker (5.17): the `shield` icon and the permission mode, its colour telling
/// how much LOW may do unasked. Each item carries its description; Auto is listed only
/// when `Hello.auto_allowed`; the last line says Shift+Tab cycles.
struct ModePicker: View {
    let model: ComposerModel

    /// "Plan" in `accent`, "Ask" in `text`, "Accept edits" in `warning`, "Auto" in `error`.
    static func tone(_ mode: PermissionMode) -> LabelTone {
        switch mode {
        case .plan: .accent
        case .ask, .unknown: .normal
        case .acceptEdits: .warning
        // As auto until lane MAC gives it its filled `warning` dot (plan 3.1.3).
        case .auto, .allowAll: .error
        }
    }

    static func menu(
        current: PermissionMode, autoAllowed: Bool,
        choose: @escaping @MainActor (PermissionMode) -> Void
    )
        -> [MenuEntry]
    {
        ComposerModes.choices(autoAllowed: autoAllowed).map { mode in
            .item(
                MenuItem(
                    ComposerModes.label(mode), detail: ComposerModes.about(mode),
                    isCurrent: mode == current, id: mode.rawValue
                ) { choose(mode) })
        } + [.note(ComposerModes.footnote)]
    }

    var body: some View {
        let mode = model.mode
        LowPicker(
            ComposerModes.label(mode), name: A11y.permissionMode, icon: .shield,
            tone: ModePicker.tone(mode), kind: .inline, opensAbove: true,
            menu: ModePicker.menu(current: mode, autoAllowed: model.autoAllowed) { [model] in
                model.setMode($0)
            })
    }
}
