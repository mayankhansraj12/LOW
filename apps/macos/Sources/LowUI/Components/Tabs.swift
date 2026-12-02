import SwiftUI

/// One tab of a tab bar.
public struct TabItem<Value: Hashable>: Identifiable {
    public var value: Value
    public var label: String
    /// Shown in place of the label when the bar shows icons only (4.5: an inspector
    /// narrower than 340), with the label as its tooltip and name.
    public var icon: Icon?
    /// A badge 6 after the label ("2", "3/5").
    public var badge: String?
    /// What the badge means, for assistive technology ("2 files", "3 of 5").
    public var badgeValue: String?
    /// The tab's shortcut, shown in its tooltip when the bar shows icons only (Changes:
    /// ⇧⌘D).
    public var shortcut: KeyAction?
    /// A 6 pt `accent` dot 6 after the label: something on the tab is live (the Agents
    /// tab while a sub-agent works). Its `badgeValue` says it ("live").
    public var dot: Bool

    public var id: Value { value }

    public init(
        _ value: Value, _ label: String, icon: Icon? = nil, badge: String? = nil,
        badgeValue: String? = nil, shortcut: KeyAction? = nil, dot: Bool = false
    ) {
        self.value = value
        self.label = label
        self.icon = icon
        self.badge = badge
        self.badgeValue = badgeValue
        self.shortcut = shortcut
        self.dot = dot
    }
}

/// A tab bar (ui-spec 5.12): `tab_bar` high (36 [30]), side padding 12, 16 between tabs, a
/// `border_subtle` line at the bottom. The selected tab's label is `text_strong` over a 2 pt
/// `accent` line on the bar's bottom line. The bar is one Tab stop; Left and Right select
/// the neighbouring tab and show its panel at once, Home and End jump. When the labels with
/// their badges do not fit, the tabs show their icons only (plan-parallel-agents 4.3).
///
///     TabBar(A11y.inspector, selection: $tab, tabs: [
///         TabItem(.changes, A11y.review, icon: .diff, badge: "2", badgeValue: "2 files"), …
///     ])
public struct TabBar<Value: Hashable>: View {
    let name: String
    @Binding var selection: Value
    let tabs: [TabItem<Value>]
    let iconsOnly: Bool
    @State private var hovered: Value?
    @FocusState private var isFocused: Bool
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.previewInteraction) private var forced
    @Environment(\.keymap) private var keymap

    public init(
        _ name: String, selection: Binding<Value>, tabs: [TabItem<Value>], iconsOnly: Bool = false
    ) {
        self.name = name
        self._selection = selection
        self.tabs = tabs
        self.iconsOnly = iconsOnly
    }

    /// The colour of a tab's label (5.12).
    public static func labelRole(isSelected: Bool, isHovered: Bool) -> ColorRole {
        isSelected ? .textStrong : isHovered ? .text : .textMuted
    }

    /// The tab list and its tabs (8.3): each tab's value is its badge in words, and the
    /// selected one is selected.
    public nonisolated static func descriptor(
        name: String, tabs: [(label: String, badgeValue: String?)], selected: Int?
    ) -> (list: A11yDescriptor, tabs: [A11yDescriptor]) {
        (
            A11yDescriptor(.tabList, name),
            tabs.enumerated().map { i, tab in
                A11yDescriptor(
                    .tab, tab.label, value: tab.badgeValue ?? "",
                    state: i == selected ? .selected : [])
            }
        )
    }

    /// The tab panel under a bar, named after its tab.
    public nonisolated static func panelDescriptor(_ label: String) -> A11yDescriptor {
        A11yDescriptor(.tabPanel, label)
    }

    public var body: some View {
        let focused = isEnabled && (isFocused || forced.contains(.focused))
        let selectedIndex = tabs.firstIndex { $0.value == selection }
        let described = TabBar.descriptor(
            name: name, tabs: tabs.map { ($0.label, $0.badgeValue) }, selected: selectedIndex)
        HStack(spacing: 0) {
            ViewThatFits(in: .horizontal) {
                row(described, focused: focused, iconsOnly: iconsOnly)
                row(described, focused: focused, iconsOnly: true)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(height: look.size.tabBar)
        .background(alignment: .bottom) {
            // Under the tabs, so the selected tab's accent line covers it.
            Rectangle().fill(look.color(.borderSubtle)).frame(height: Tokens.Stroke.hairline)
        }
        .focusable(isEnabled, interactions: .activate)
        .focused($isFocused)
        .focusEffectDisabled()
        .onKeyPress(keys: [.leftArrow, .rightArrow, .home, .end]) { press in
            let move: SegmentMove =
                switch press.key {
                case .leftArrow: .previous
                case .rightArrow: .next
                case .home: .first
                default: .last
                }
            let values = tabs.map(\.value)
            if let value = Segmented.step(
                values, enabled: values.map { _ in true }, from: selection, by: move)
            {
                selection = value
            }
            return .handled
        }
        .accessibility(described.list, grouping: .contain)
    }

    /// The tabs side by side, with their labels or icons only.
    private func row(
        _ described: (list: A11yDescriptor, tabs: [A11yDescriptor]), focused: Bool,
        iconsOnly: Bool
    ) -> some View {
        HStack(spacing: Tokens.Space.sp16) {
            ForEach(Array(tabs.enumerated()), id: \.element.id) { i, tab in
                tabView(tab, focused: focused, iconsOnly: iconsOnly)
                    .accessibility(described.tabs[i], grouping: .combine)
                    .accessibilityAction { selection = tab.value }
            }
        }
        .fixedSize(horizontal: true, vertical: false)
    }

    private func tabView(_ tab: TabItem<Value>, focused: Bool, iconsOnly: Bool) -> some View {
        let selected = tab.value == selection
        let hovered = isEnabled && (hovered == tab.value || forced.contains(.hover) && !selected)
        let role: ColorRole =
            isEnabled ? TabBar.labelRole(isSelected: selected, isHovered: hovered) : .textDisabled
        return HStack(spacing: Tokens.Space.sp6) {
            if iconsOnly, let icon = tab.icon {
                LowIcon(icon)
            } else {
                Text(tab.label).lowFont(.uiMedium).lineLimit(1)
            }
            if let badge = tab.badge {
                Badge(badge)
            }
            if tab.dot {
                Circle()
                    .fill(look.color(.accent))
                    .frame(width: Tokens.Space.sp6, height: Tokens.Space.sp6)
                    .transition(.opacity)
                    .accessibilityHidden(true)
            }
        }
        .animation(look.animation(.fast), value: tab.dot)
        .foregroundStyle(look.color(role))
        .focusRing(focused && selected, corner: Tokens.Radius.xs)
        .frame(maxHeight: .infinity)
        .overlay(alignment: .bottom) {
            if selected {
                Rectangle().fill(look.color(.accent)).frame(height: Tokens.Stroke.focus)
            }
        }
        .contentShape(Rectangle())
        // An icon without a label has a tooltip with its name and shortcut (5.1).
        .help(
            iconsOnly
                ? IconButton.tooltip(tab.label, shortcut: tab.shortcut.map { keymap.chord($0) })
                : ""
        )
        .onHover { inside in
            if inside {
                self.hovered = tab.value
            } else if self.hovered == tab.value {
                self.hovered = nil
            }
        }
        .onTapGesture {
            if isEnabled { selection = tab.value }
        }
    }
}
