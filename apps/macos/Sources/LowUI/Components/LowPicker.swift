import AppKit
import SwiftUI

/// What sits at the right of a menu item (5.5): a keycap, or a value in `small`
/// `text_muted`.
public enum MenuTrailing: Hashable, Sendable {
    case keycap(KeyAction)
    case chord(KeyChord)
    case value(String)
}

/// One item of a menu (5.5).
public struct MenuItem: Identifiable {
    public var id: String
    public var title: String
    /// A line under the label in `small` `text_muted`, wrapping to two lines at most; the
    /// item is then at least 44 high.
    public var detail: String?
    /// An icon 16 in place of the check column.
    public var icon: Icon?
    /// The current value: the check glyph in `accent` in the check column.
    public var isCurrent: Bool
    public var trailing: MenuTrailing?
    public var isEnabled: Bool
    /// Why a disabled item cannot be chosen, shown at its right.
    public var reason: String?
    /// The label in `error`. Destructive items are last, after a separator, and end in an
    /// ellipsis because they ask before acting (7.5).
    public var isDestructive: Bool
    public var action: @MainActor () -> Void

    public init(
        _ title: String, detail: String? = nil, icon: Icon? = nil, isCurrent: Bool = false,
        trailing: MenuTrailing? = nil, isEnabled: Bool = true, reason: String? = nil,
        isDestructive: Bool = false, id: String? = nil,
        action: @escaping @MainActor () -> Void
    ) {
        self.id = id ?? title
        self.title = title
        self.detail = detail
        self.icon = icon
        self.isCurrent = isCurrent
        self.trailing = trailing
        self.isEnabled = isEnabled
        self.reason = reason
        self.isDestructive = isDestructive
        self.action = action
    }

    /// Role, name, value and state of a drawn menu's item: a button, its description the
    /// value, checked when it is the current value, disabled with its reason as the value.
    public var descriptor: A11yDescriptor {
        var state: A11yState = isCurrent ? .checked : []
        if !isEnabled { state.insert(.disabled) }
        let value = !isEnabled ? reason ?? "" : detail ?? ""
        return A11yDescriptor(.button, title, value: value, state: state)
    }
}

/// One line of a menu (5.5). Menus are flat: no submenus.
public enum MenuEntry: Identifiable {
    case item(MenuItem)
    /// A group head in `micro` `text_muted` ("On this computer").
    case head(String)
    /// A 1 pt `border_subtle` line, 4 above and below.
    case separator
    /// A line of `small` `text_muted` that cannot be chosen ("Shift+Tab cycles").
    case note(String)

    public var id: String {
        switch self {
        case .item(let item): "item:" + item.id
        case .head(let text): "head:" + text
        case .separator: "separator"
        case .note(let text): "note:" + text
        }
    }
}

/// The kinds of picker (5.5).
public enum PickerKind: Hashable, Sendable {
    /// In the composer: no outline, `small` at weight 500, at most 220 wide.
    case inline
    /// In forms: fill `surface`, 1 pt `border`, `control` high, 220 wide.
    case outlined
    /// In forms beside text fields: as `outlined`, `input` high and as wide as the form.
    case field
}

/// The colour of a picker's label, for the mode picker (5.17): "Plan" in `accent`, "Ask" in
/// `text`, "Accept edits" in `warning`, "Auto" in `error`.
public enum LabelTone: Hashable, Sendable {
    case normal
    case accent
    case warning
    case error

    var role: ColorRole {
        switch self {
        case .normal: .text
        case .accent: .accent
        case .warning: .warning
        case .error: .error
        }
    }
}

/// A picker (5.5): its closed state drawn by LOW, its menu the system's. Space, Enter or
/// Down opens the menu; Esc closes it and focus stays on the picker.
public struct LowPicker: View {
    let label: String
    let placeholder: String?
    let name: String
    let icon: Icon?
    let tone: LabelTone
    let kind: PickerKind
    let opensAbove: Bool
    let entries: [MenuEntry]
    let openRequest: Int
    /// A small mark on the icon's lower trailing corner (the mode picker's state dot), or
    /// before the label when there is no icon. Not read by assistive technology: the
    /// label says the same.
    let mark: AnyView?
    /// The menu's width when it must not follow the picker's (the mode menu's 320).
    let menuWidth: CGFloat?
    @State private var isOpen = false
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled

    /// - Parameters:
    ///   - label: the current choice.
    ///   - name: the accessible name (`A11y.permissionMode`).
    ///   - opensAbove: pickers in the composer open their menu above.
    ///   - openRequest: the menu opens each time it changes (a menu bar item).
    ///   - mark: the leading mark slot: drawn on the icon's lower trailing corner, or
    ///     before the label without an icon.
    ///   - placeholder: shown in `text_muted` while `label` is empty ("Choose a model"),
    ///     and the accessible value then (5.5): a picker never shows an empty label.
    public init(
        _ label: String, name: String, icon: Icon? = nil, tone: LabelTone = .normal,
        kind: PickerKind = .inline, opensAbove: Bool = false, openRequest: Int = 0,
        mark: AnyView? = nil, placeholder: String? = nil, menuWidth: CGFloat? = nil,
        menu: [MenuEntry]
    ) {
        self.mark = mark
        self.menuWidth = menuWidth
        self.label = label
        self.placeholder = placeholder
        self.name = name
        self.icon = icon
        self.tone = tone
        self.kind = kind
        self.opensAbove = opensAbove
        self.openRequest = openRequest
        self.entries = menu
    }

    /// How a picker is painted (5.5): inline pickers take the `hover` layer when hovered or
    /// open; outlined ones a `border_strong` outline when hovered.
    public static func appearance(_ kind: PickerKind, tone: LabelTone, state: ControlState)
        -> Appearance
    {
        let foreground: ColorRole = state.isEnabled ? tone.role : .textDisabled
        switch kind {
        case .inline:
            let active = state.isHovered || state.isSelected
            return Appearance(
                layers: state.isPressed ? [.pressed] : active ? [.hover] : [],
                foreground: foreground)
        case .outlined, .field:
            guard state.isEnabled else {
                return Appearance(outline: .borderSubtle, foreground: .textDisabled)
            }
            return Appearance(
                fill: .surface, layers: state.isPressed ? [.pressed] : [],
                outline: state.isHovered || state.isSelected ? .borderStrong : .border,
                foreground: foreground)
        }
    }

    /// What the picker shows: its label, or its placeholder while the label is empty.
    public nonisolated static func shown(label: String, placeholder: String?)
        -> (text: String, isPlaceholder: Bool)
    {
        if label.isEmpty, let placeholder { return (placeholder, true) }
        return (label, false)
    }

    /// Role, name and value (8.3): a button with a menu, its value the current choice.
    public nonisolated static func descriptor(name: String, value: String, isEnabled: Bool = true)
        -> A11yDescriptor
    {
        A11yDescriptor(.menuButton, name, value: value, state: isEnabled ? [] : .disabled)
    }

    public var body: some View {
        Button {
            isOpen = true
        } label: {
            Interactive(isSelected: isOpen) { state in content(state) }
        }
        .pressReporting()
        .focusEffectDisabled()
        .onKeyPress(keys: [.return, .downArrow]) { _ in
            isOpen = true
            return .handled
        }
        .onChange(of: openRequest) {
            if isEnabled { isOpen = true }
        }
        .background(alignment: .leading) {
            // The menu is at least as wide as this view (`MenuRequest.present`).
            if isOpen {
                NativeMenuHost(entries: entries, above: opensAbove, look: look) { isOpen = false }
                    .frame(width: menuWidth)
            }
        }
        .help(shown.text)
        .accessibility(LowPicker.descriptor(name: name, value: shown.text, isEnabled: isEnabled))
    }

    /// The width of an inline picker at most, and of an outlined one (5.5).
    static let width: CGFloat = 220

    /// How far the mark sits past the icon's lower trailing corner, as the egui app paints
    /// the mode dot on the shield.
    static let markOffset: CGFloat = 1

    private var shown: (text: String, isPlaceholder: Bool) {
        LowPicker.shown(label: label, placeholder: placeholder)
    }

    private func content(_ state: ControlState) -> some View {
        let a = LowPicker.appearance(kind, tone: tone, state: state)
        let inline = kind == .inline
        let shown = shown
        let row = HStack(spacing: Tokens.Space.sp4) {
            if let icon {
                LowIcon(icon, size: .small)
                    .foregroundStyle(look.color(state.isEnabled ? .textMuted : .textDisabled))
                    .overlay(alignment: .bottomTrailing) {
                        if let mark {
                            mark
                                .offset(x: LowPicker.markOffset, y: LowPicker.markOffset)
                                .accessibilityHidden(true)
                        }
                    }
            } else if let mark {
                mark.accessibilityHidden(true)
            }
            Text(shown.text)
                .lowFont(inline ? .small : .ui, weight: inline ? .medium : nil)
                .foregroundStyle(
                    shown.isPlaceholder && state.isEnabled
                        ? AnyShapeStyle(look.color(.textMuted)) : AnyShapeStyle(.foreground)
                )
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
            LowIcon(.chevronDown, size: .mini)
                .foregroundStyle(look.color(state.isEnabled ? .textMuted : .textDisabled))
        }
        .padding(.leading, inline ? Tokens.Space.sp8 : 10)
        .padding(.trailing, inline ? Tokens.Space.sp6 : Tokens.Space.sp8)
        .frame(height: kind == .field ? look.size.input : look.size.control)
        return Group {
            switch kind {
            case .inline: CappedWidth(LowPicker.width) { row }
            case .outlined: row.frame(width: LowPicker.width, alignment: .leading)
            case .field: row.frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .paint(a, corner: Tokens.Radius.sm)
        .focusRing(state.isFocused, corner: Tokens.Radius.sm)
    }
}

// MARK: - The system menu

/// Shows a menu with the system's look (9.2) for as long as it is in the view tree: on
/// appearing it opens the menu at its own frame, and calls `onClose` once the menu closes.
/// It exists only while a menu is open, so nothing AppKit-backed sits in the tree at rest.
struct NativeMenuHost: NSViewRepresentable {
    let entries: [MenuEntry]
    let above: Bool
    let look: Look
    let onClose: () -> Void
    @Environment(\.keymap) private var keymap

    func makeNSView(context: Context) -> NSView {
        let view = NSView()
        let request = MenuRequest(
            entries: entries, above: above, look: look, keymap: keymap, onClose: onClose)
        Task { @MainActor in
            await Task.yield()
            request.present(in: view)
        }
        return view
    }

    func updateNSView(_ nsView: NSView, context: Context) {}
}

/// One opening of a system menu.
@MainActor
final class MenuRequest: NSObject {
    let entries: [MenuEntry]
    let above: Bool
    let look: Look
    let keymap: Keymap
    let onClose: () -> Void
    private var actions: [@MainActor () -> Void] = []

    init(
        entries: [MenuEntry], above: Bool, look: Look, keymap: Keymap,
        onClose: @escaping () -> Void
    ) {
        self.entries = entries
        self.above = above
        self.look = look
        self.keymap = keymap
        self.onClose = onClose
    }

    func present(in view: NSView) {
        defer { onClose() }
        guard view.window != nil else { return }
        let menu = makeMenu()
        menu.minimumWidth = max(Tokens.Layout.menuMinW, view.bounds.width)
        let gap = Tokens.Space.sp4
        let y: CGFloat
        if above {
            y = view.isFlipped ? -gap - menu.size.height : view.bounds.maxY + gap + menu.size.height
        } else {
            y = view.isFlipped ? view.bounds.maxY + gap : view.bounds.minY - gap
        }
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: y), in: view)
    }

    /// The menu of the entries, with the theme's appearance.
    func makeMenu() -> NSMenu {
        let menu = NSMenu()
        menu.autoenablesItems = false
        menu.appearance = NSAppearance(named: look.palette.dark ? .darkAqua : .aqua)
        for entry in entries {
            switch entry {
            case .item(let item): menu.addItem(makeItem(item))
            case .head(let text): menu.addItem(NSMenuItem.sectionHeader(title: text))
            case .separator: menu.addItem(.separator())
            case .note(let text):
                let note = NSMenuItem(title: text, action: nil, keyEquivalent: "")
                note.isEnabled = false
                note.attributedTitle = NSAttributedString(
                    string: text,
                    attributes: [
                        .font: NSFont.systemFont(ofSize: Tokens.TypeScale.small.size),
                        .foregroundColor: NSColor.secondaryLabelColor,
                    ])
                menu.addItem(note)
            }
        }
        return menu
    }

    private func makeItem(_ item: MenuItem) -> NSMenuItem {
        let menuItem = NSMenuItem(
            title: item.title, action: #selector(fire(_:)), keyEquivalent: "")
        menuItem.target = self
        menuItem.tag = actions.count
        actions.append(item.action)
        menuItem.isEnabled = item.isEnabled
        menuItem.state = item.isCurrent ? .on : .off
        if let symbol = item.icon?.symbol {
            menuItem.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)
        }
        switch item.trailing {
        case .keycap(let action): setKey(menuItem, keymap.chord(action))
        case .chord(let chord): setKey(menuItem, chord)
        case .value(let value): menuItem.badge = NSMenuItemBadge(string: value)
        case nil: break
        }
        if !item.isEnabled, let reason = item.reason {
            menuItem.badge = NSMenuItemBadge(string: reason)
        }
        var attributes: [NSAttributedString.Key: Any] = [:]
        if item.isDestructive {
            attributes[.foregroundColor] = NSColor(look.color(.error))
        }
        if let detail = item.detail {
            if #available(macOS 15, *), !item.isDestructive {
                menuItem.subtitle = detail
            } else {
                let title = NSMutableAttributedString(string: item.title, attributes: attributes)
                title.append(
                    NSAttributedString(
                        string: "\n" + detail,
                        attributes: [
                            .font: NSFont.systemFont(ofSize: Tokens.TypeScale.small.size),
                            .foregroundColor: NSColor.secondaryLabelColor,
                        ]))
                menuItem.attributedTitle = title
            }
        } else if !attributes.isEmpty {
            menuItem.attributedTitle = NSAttributedString(
                string: item.title, attributes: attributes)
        }
        return menuItem
    }

    private func setKey(_ item: NSMenuItem, _ chord: KeyChord) {
        let key: String =
            switch chord.key {
            case .character(let c): String(c).lowercased()
            case .enter: "\r"
            case .escape: "\u{1b}"
            case .tab: "\t"
            case .space: " "
            case .backspace: "\u{8}"
            case .forwardDelete: String(UnicodeScalar(UInt16(NSDeleteFunctionKey))!)
            case .up: String(UnicodeScalar(UInt16(NSUpArrowFunctionKey))!)
            case .down: String(UnicodeScalar(UInt16(NSDownArrowFunctionKey))!)
            case .left: String(UnicodeScalar(UInt16(NSLeftArrowFunctionKey))!)
            case .right: String(UnicodeScalar(UInt16(NSRightArrowFunctionKey))!)
            case .home: String(UnicodeScalar(UInt16(NSHomeFunctionKey))!)
            case .end: String(UnicodeScalar(UInt16(NSEndFunctionKey))!)
            case .pageUp: String(UnicodeScalar(UInt16(NSPageUpFunctionKey))!)
            case .pageDown: String(UnicodeScalar(UInt16(NSPageDownFunctionKey))!)
            case .function(let n): String(UnicodeScalar(UInt16(NSF1FunctionKey + n - 1))!)
            }
        item.keyEquivalent = key
        var mask: NSEvent.ModifierFlags = []
        if chord.modifiers.contains(.control) { mask.insert(.control) }
        if chord.modifiers.contains(.option) { mask.insert(.option) }
        if chord.modifiers.contains(.shift) { mask.insert(.shift) }
        if chord.modifiers.contains(.command) { mask.insert(.command) }
        item.keyEquivalentModifierMask = mask
    }

    @objc private func fire(_ sender: NSMenuItem) {
        guard actions.indices.contains(sender.tag) else { return }
        actions[sender.tag]()
    }
}

extension View {
    /// A context menu (7.5) of the same entries a menu takes: the system's menu, opened at
    /// the pointer with the secondary button, or below the view with Shift+F10 while it, or
    /// something in it, has keyboard focus.
    public func lowContextMenu(_ entries: [MenuEntry]) -> some View {
        modifier(LowContextMenu(entries: entries))
    }
}

private struct LowContextMenu: ViewModifier {
    let entries: [MenuEntry]
    @State private var isOpen = false
    @Environment(\.look) private var look

    /// F10, which with Shift opens the context menu of the focused item.
    private static let f10 = KeyEquivalent(Character(UnicodeScalar(UInt16(NSF10FunctionKey))!))

    func body(content: Content) -> some View {
        if entries.isEmpty {
            content
        } else {
            content
                .contextMenu {
                    ForEach(Array(entries.enumerated()), id: \.offset) { _, entry in
                        switch entry {
                        case .item(let item):
                            Button(role: item.isDestructive ? .destructive : nil) {
                                item.action()
                            } label: {
                                if let symbol = item.icon?.symbol {
                                    Label(item.title, systemImage: symbol)
                                } else {
                                    Text(item.title)
                                }
                            }
                            .disabled(!item.isEnabled)
                        case .head(let text):
                            Text(text)
                        case .separator:
                            Divider()
                        case .note(let text):
                            Text(text)
                        }
                    }
                }
                .onKeyPress(keys: [LowContextMenu.f10]) { press in
                    guard press.modifiers.contains(.shift) else { return .ignored }
                    isOpen = true
                    return .handled
                }
                .background {
                    if isOpen {
                        NativeMenuHost(entries: entries, above: false, look: look) {
                            isOpen = false
                        }
                    }
                }
        }
    }
}

// MARK: - The drawn menu

/// A menu drawn by LOW (5.5), for the gallery and for surfaces that are LOW's own (the
/// completion popup's items follow the same anatomy). On macOS, pickers and context menus
/// show the system's menu instead.
public struct MenuPanel: View {
    let entries: [MenuEntry]
    let highlighted: String?
    @Environment(\.look) private var look

    /// - Parameter highlighted: the id of the item the arrow keys are on.
    public init(_ entries: [MenuEntry], highlighted: String? = nil) {
        self.entries = entries
        self.highlighted = highlighted
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            // By position: separators, and items with the same title, repeat their ids.
            ForEach(Array(entries.enumerated()), id: \.offset) { _, entry in
                switch entry {
                case .item(let item):
                    MenuRow(item: item, isHighlighted: item.id == highlighted)
                case .head(let text):
                    Text(text)
                        .lowFont(.micro)
                        .foregroundStyle(look.color(.textMuted))
                        .padding(.horizontal, Tokens.Space.sp8)
                        .frame(height: look.scaled(24))
                        .accessibilityAddTraits(.isHeader)
                case .separator:
                    Rectangle()
                        .fill(look.color(.borderSubtle))
                        .frame(height: Tokens.Stroke.hairline)
                        .padding(.vertical, Tokens.Space.sp4)
                case .note(let text):
                    Text(text)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                        .padding(.horizontal, Tokens.Space.sp8)
                        .frame(minHeight: look.size.row)
                }
            }
        }
        .padding(Tokens.Space.sp4)
        .frame(minWidth: Tokens.Layout.menuMinW, maxWidth: Tokens.Layout.menuMaxW)
        .fixedSize()
        .floatingSurface(.overlay, corner: Tokens.Radius.lg)
    }
}

/// An item of a drawn menu: a 12 check column or an icon 16, the label, and a keycap or a
/// value at the right; 44 high with a description.
struct MenuRow: View {
    let item: MenuItem
    let isHighlighted: Bool
    @Environment(\.look) private var look

    var body: some View {
        Button {
            item.action()
        } label: {
            Interactive(isSelected: isHighlighted) { state in content(state) }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter { item.action() }
        .disabled(!item.isEnabled)
        .accessibility(item.descriptor)
    }

    private func content(_ state: ControlState) -> some View {
        let enabled = item.isEnabled
        let label: ColorRole = !enabled ? .textDisabled : item.isDestructive ? .error : .text
        return HStack(spacing: Tokens.Space.sp8) {
            if let icon = item.icon {
                // Icons take the colour of the text they sit with (3.9).
                LowIcon(icon).foregroundStyle(look.color(label))
            } else {
                LowGlyph(.check)
                    .foregroundStyle(look.color(.accent))
                    .opacity(item.isCurrent ? 1 : 0)
            }
            VStack(alignment: .leading, spacing: 0) {
                Text(item.title).lowFont(.ui).foregroundStyle(look.color(label)).lineLimit(1)
                if let detail = item.detail {
                    // Two lines at most, then an ellipsis (5.5).
                    Text(detail).lowFont(.small).foregroundStyle(look.color(.textMuted))
                        .lineLimit(2)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: Tokens.Space.sp8)
            if !enabled, let reason = item.reason {
                Text(reason).lowFont(.small).foregroundStyle(look.color(.textDisabled))
            } else {
                switch item.trailing {
                case .keycap(let action): Keycap(action)
                case .chord(let chord): Keycap(.chord(chord))
                case .value(let value):
                    Text(value).lowFont(.small).foregroundStyle(look.color(.textMuted))
                case nil: EmptyView()
                }
            }
        }
        .padding(.horizontal, Tokens.Space.sp8)
        .padding(.vertical, item.detail == nil ? 0 : Tokens.Space.sp4)
        .frame(
            minHeight: item.detail == nil ? look.size.row : look.scaled(44),
            maxHeight: item.detail == nil ? look.size.row : nil
        )
        .background {
            if state.isHovered || state.isSelected {
                RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                    .fill(look.layer(.hover))
            }
        }
        .focusRing(state.isFocused, corner: Tokens.Radius.sm, inside: true)
    }
}
