import SwiftUI

/// The roles of ui-spec 8.3, as the table names them.
public enum A11yRole: String, CaseIterable, Hashable, Sendable {
    case button
    case toggleButton = "toggle button"
    case menuButton = "button with menu"
    case radioGroup = "radio group"
    case radio
    case checkbox
    case toggle
    case tabList = "tab list"
    case tab
    case tabPanel = "tab panel"
    case list
    case row
    case item
    case heading
    case textField = "text field"
    case multilineTextField = "multi-line text field"
    case textArea = "text area"
    case progressIndicator = "progress indicator"
    case image
    case text
    case status
    case alert
    case group
    case dialog
    /// A pane's grip (AppKit's splitter).
    case splitter
}

/// The states of ui-spec 8.3 that assistive technology reports beside the value.
public struct A11yState: OptionSet, Hashable, Sendable {
    public let rawValue: Int

    public init(rawValue: Int) {
        self.rawValue = rawValue
    }

    public static let selected = A11yState(rawValue: 1 << 0)
    public static let pressed = A11yState(rawValue: 1 << 1)
    public static let checked = A11yState(rawValue: 1 << 2)
    public static let mixed = A11yState(rawValue: 1 << 3)
    public static let expanded = A11yState(rawValue: 1 << 4)
    public static let collapsed = A11yState(rawValue: 1 << 5)
    public static let disabled = A11yState(rawValue: 1 << 6)

    /// The words of the states that are set, in a fixed order: "selected, expanded".
    public var words: [String] {
        let all: [(A11yState, String)] = [
            (.selected, "selected"), (.pressed, "pressed"), (.checked, "checked"),
            (.mixed, "mixed"), (.expanded, "expanded"), (.collapsed, "collapsed"),
            (.disabled, "disabled"),
        ]
        return all.filter { contains($0.0) }.map(\.1)
    }
}

/// What assistive technology learns about one element: its role, its name, its value and
/// its state (ui-spec 8.3). Every component has a pure `descriptor` function that returns
/// this for its inputs, and draws its accessibility from it, so tests check the one place.
public struct A11yDescriptor: Hashable, Sendable, CustomStringConvertible {
    public var role: A11yRole
    public var name: String
    /// The value, or "" when the element has none.
    public var value: String
    public var state: A11yState
    /// The keyboard shortcut, as a macOS keycap shows it ("⌘B"), or nil.
    public var shortcut: String?

    public init(
        _ role: A11yRole, _ name: String, value: String = "", state: A11yState = [],
        shortcut: String? = nil
    ) {
        self.role = role
        self.name = name
        self.value = value
        self.state = state
        self.shortcut = shortcut
    }

    public var description: String {
        var parts = [role.rawValue, name]
        if !value.isEmpty { parts.append(value) }
        parts += state.words
        return parts.joined(separator: " | ")
    }

    /// The value assistive technology reads: the value, then the expanded or collapsed
    /// state, which SwiftUI cannot report on its own for a custom row.
    var spokenValue: String {
        var parts: [String] = value.isEmpty ? [] : [value]
        if state.contains(.expanded) { parts.append("expanded") }
        if state.contains(.collapsed) { parts.append("collapsed") }
        if state.contains(.mixed) { parts.append("mixed") }
        return parts.joined(separator: ", ")
    }

    /// The traits SwiftUI has for the role and state.
    var traits: AccessibilityTraits {
        var traits: AccessibilityTraits =
            switch role {
            case .button, .menuButton, .radio, .tab, .checkbox, .toggle: .isButton
            case .toggleButton: [.isButton, .isToggle]
            case .heading: .isHeader
            case .tabList: .isTabBar
            case .image: .isImage
            case .text, .alert: .isStaticText
            case .status: [.isStaticText, .updatesFrequently]
            case .progressIndicator: .updatesFrequently
            case .dialog: .isModal
            case .textArea, .textField, .multilineTextField, .radioGroup, .list, .row, .item,
                .tabPanel, .group, .splitter:
                []
            }
        if !state.isDisjoint(with: [.selected, .pressed, .checked]) {
            traits.formUnion(.isSelected)
        }
        return traits
    }
}

/// How a view carrying a descriptor relates to the elements inside it.
public enum A11yGrouping: Hashable, Sendable {
    /// The view is already one element (a button): the descriptor labels it.
    case control
    /// The view becomes one element and its children are not read on their own (a chip, a
    /// bar, a composed row).
    case combine
    /// The view becomes an element that contains its children (a list, a tab list).
    case contain
}

extension View {
    /// Gives this view the role, name, value and state of `descriptor`.
    public func accessibility(_ descriptor: A11yDescriptor, grouping: A11yGrouping = .control)
        -> some View
    {
        modifier(DescriptorModifier(descriptor: descriptor, grouping: grouping))
    }
}

private struct DescriptorModifier: ViewModifier {
    let descriptor: A11yDescriptor
    let grouping: A11yGrouping

    func body(content: Content) -> some View {
        switch grouping {
        case .control:
            labelled(content)
        case .combine:
            labelled(content.accessibilityElement(children: .ignore))
        case .contain:
            labelled(content.accessibilityElement(children: .contain))
        }
    }

    private func labelled(_ view: some View) -> some View {
        view
            .accessibilityLabel(Text(descriptor.name))
            .accessibilityValue(Text(descriptor.spokenValue))
            .accessibilityAddTraits(descriptor.traits)
    }
}
