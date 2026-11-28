import SwiftUI

/// The sizes of an icon button (5.3).
public enum IconButtonSize: Hashable, Sendable, CaseIterable {
    /// A square of `control` (28 [24]) with an icon 16.
    case regular
    /// A square of 24 with an icon 14: buttons inside rows, fields and cards.
    case small
}

/// An icon button (ui-spec 5.3): a square with an icon in `text_muted`. It always has a
/// name and a tooltip showing the name and its shortcut ("Sidebar (⌘B)"). A toggle icon
/// button reports its pressed state to assistive technology.
///
///     IconButton(.sidebar, name: A11y.sidebar, isOn: $open, shortcut: .sidebar)
public struct IconButton: View {
    let icon: Icon
    let name: String
    let shortcut: KeyAction?
    let size: IconButtonSize
    let isOn: Binding<Bool>?
    let menu: [MenuEntry]?
    /// What assistive technology reads as its value: the filter's choices in effect.
    var value = ""
    let action: () -> Void
    @State private var menuOpen = false
    @Environment(\.look) private var look
    @Environment(\.keymap) private var keymap
    @Environment(\.isEnabled) private var isEnabled

    /// An icon button that runs an action.
    public init(
        _ icon: Icon, name: String, shortcut: KeyAction? = nil,
        size: IconButtonSize = .regular, action: @escaping () -> Void
    ) {
        self.icon = icon
        self.name = name
        self.shortcut = shortcut
        self.size = size
        self.isOn = nil
        self.menu = nil
        self.action = action
    }

    /// A toggle icon button (the sidebar and inspector toggles): pressed while on.
    public init(
        _ icon: Icon, name: String, isOn: Binding<Bool>, shortcut: KeyAction? = nil,
        size: IconButtonSize = .regular
    ) {
        self.icon = icon
        self.name = name
        self.shortcut = shortcut
        self.size = size
        self.isOn = isOn
        self.menu = nil
        self.action = {}
    }

    /// An icon button that opens a menu ("More actions"); `value` is what assistive
    /// technology reads besides the name ("Grouped by project, archived shown").
    public init(
        _ icon: Icon, name: String, shortcut: KeyAction? = nil,
        size: IconButtonSize = .regular, value: String = "", menu: [MenuEntry]
    ) {
        self.icon = icon
        self.name = name
        self.shortcut = shortcut
        self.size = size
        self.isOn = nil
        self.menu = menu
        self.value = value
        self.action = {}
    }

    /// The side of the square in a look.
    public static func side(_ size: IconButtonSize, look: Look) -> CGFloat {
        size == .small ? look.scaled(24) : look.size.control
    }

    /// How an icon button is painted (the table of 5.3): hovered, the `hover` layer and the
    /// icon in `text`; pressed or toggled on, the `selected` layer and the icon in `text`.
    public static func appearance(state: ControlState, isOn: Bool) -> Appearance {
        guard state.isEnabled else { return Appearance(foreground: .textDisabled) }
        if state.isPressed || isOn {
            return Appearance(layers: [.selected], foreground: .text)
        }
        if state.isHovered {
            return Appearance(layers: [.hover], foreground: .text)
        }
        return Appearance(foreground: .textMuted)
    }

    /// The tooltip: the name, and the shortcut in brackets (9.2).
    public nonisolated static func tooltip(_ name: String, shortcut: KeyChord?) -> String {
        guard let shortcut else { return name }
        return "\(name) (\(shortcut.display))"
    }

    /// Role, name and value (8.3): a toggle button reports whether it is pressed; an icon
    /// button with a menu is a button with a menu.
    public nonisolated static func descriptor(
        name: String, isOn: Bool? = nil, hasMenu: Bool = false, shortcut: KeyChord? = nil,
        isEnabled: Bool = true, value: String = ""
    ) -> A11yDescriptor {
        var state: A11yState = isEnabled ? [] : .disabled
        if isOn == true { state.insert(.pressed) }
        let role: A11yRole = isOn != nil ? .toggleButton : hasMenu ? .menuButton : .button
        return A11yDescriptor(
            role, name, value: value, state: state, shortcut: shortcut?.display)
    }

    public var body: some View {
        let chord = shortcut.map { keymap.chord($0) }
        Button(action: activate) {
            Interactive(isSelected: menuOpen) { state in content(state) }
        }
        .buttonStyle(PressReporting())
        .focusEffectDisabled()
        .activatesOnEnter(activate)
        .background {
            if menuOpen, let menu {
                NativeMenuHost(entries: menu, above: false, look: look) { menuOpen = false }
            }
        }
        .help(IconButton.tooltip(name, shortcut: chord))
        .accessibility(
            IconButton.descriptor(
                name: name, isOn: isOn?.wrappedValue, hasMenu: menu != nil, shortcut: chord,
                isEnabled: isEnabled, value: value))
    }

    private func activate() {
        if let isOn {
            isOn.wrappedValue.toggle()
        } else if menu != nil {
            menuOpen = true
        } else {
            action()
        }
    }

    private func content(_ state: ControlState) -> some View {
        let side = IconButton.side(size, look: look)
        let a = IconButton.appearance(
            state: state, isOn: (isOn?.wrappedValue ?? false) || menuOpen)
        return LowIcon(icon, size: size == .small ? .small : .regular)
            .frame(width: side, height: side)
            .paint(a, corner: Tokens.Radius.sm)
            .focusRing(state.isFocused, corner: Tokens.Radius.sm)
    }
}
