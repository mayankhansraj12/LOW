import SwiftUI

/// A radio card (ui-spec 5.7): a choice with an explanation. Radius `r.md`, fill `surface`,
/// 1 pt `border`, padding 12, 10 between parts: an icon 16, a title in `ui_strong`
/// `text_strong` over a description in `small` `text_muted`, and a radio at the right.
/// Hovered, a `border_strong` outline; selected, an `accent` outline and the `accent_soft`
/// layer. The whole card is the target.
public struct RadioCard: View {
    let title: String
    let detail: String
    let icon: Icon?
    let tag: String?
    let isSelected: Bool
    let action: () -> Void
    @Environment(\.look) private var look
    @Environment(\.radioCardFillsHeight) private var fillsHeight

    /// - Parameter tag: an accent chip 8 after the title ("Recommended"), as the
    ///   onboarding mockup draws it.
    public init(
        _ title: String, detail: String, icon: Icon? = nil, tag: String? = nil,
        isSelected: Bool, action: @escaping () -> Void
    ) {
        self.title = title
        self.detail = detail
        self.icon = icon
        self.tag = tag
        self.isSelected = isSelected
        self.action = action
    }

    /// How a radio card is painted.
    public static func appearance(state: ControlState) -> Appearance {
        guard state.isEnabled else {
            return Appearance(outline: .borderSubtle, foreground: .textDisabled)
        }
        if state.isSelected {
            return Appearance(
                fill: .surface, layers: [.accentSoft], outline: .accent, foreground: .text)
        }
        return Appearance(
            fill: .surface, outline: state.isHovered ? .borderStrong : .border, foreground: .text)
    }

    /// Role, name, value and state (8.3): a radio, its title the name and its description
    /// the value.
    public nonisolated static func descriptor(_ title: String, detail: String, isSelected: Bool)
        -> A11yDescriptor
    {
        A11yDescriptor(.radio, title, value: detail, state: isSelected ? .checked : [])
    }

    public var body: some View {
        Button(action: action) {
            Interactive(isSelected: isSelected) { state in content(state) }
        }
        .buttonStyle(PressReporting())
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .accessibility(RadioCard.descriptor(title, detail: detail, isSelected: isSelected))
    }

    private func content(_ state: ControlState) -> some View {
        let enabled = state.isEnabled
        return HStack(alignment: .top, spacing: 10) {
            if let icon {
                // Icons take the colour of the text they sit with (3.9).
                LowIcon(icon).foregroundStyle(look.color(enabled ? .text : .textDisabled))
            }
            // The description 2 below the title, as the mockup sets it.
            VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                HStack(spacing: Tokens.Space.sp8) {
                    Text(title)
                        .lowFont(.uiStrong)
                        .foregroundStyle(look.color(enabled ? .textStrong : .textDisabled))
                    if let tag {
                        Chip(tag, variant: .accent)
                    }
                }
                Text(detail)
                    .lowFont(.small)
                    .foregroundStyle(look.color(enabled ? .textMuted : .textDisabled))
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Radio(
                isOn: isSelected,
                state: ControlState(isHovered: state.isHovered, isEnabled: enabled))
        }
        .padding(Tokens.Space.sp12)
        .frame(maxHeight: fillsHeight ? .infinity : nil, alignment: .top)
        .paint(RadioCard.appearance(state: state), corner: Tokens.Radius.md)
        .focusRing(state.isFocused, corner: Tokens.Radius.md)
    }
}

private struct RadioCardFillsHeightKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// Cards in a row grow together to the tallest one.
    var radioCardFillsHeight: Bool {
        get { self[RadioCardFillsHeightKey.self] }
        set { self[RadioCardFillsHeightKey.self] = newValue }
    }
}

/// Takes a control out of the Tab order while `isOn`.
struct Unfocusable: ViewModifier {
    let isOn: Bool

    func body(content: Content) -> some View {
        if isOn {
            content.focusable(false)
        } else {
            content
        }
    }
}

/// How the radio cards of a group are laid out, as onboarding uses them (6.3).
public enum RadioCardLayout: Hashable, Sendable {
    /// In one row, equal widths, 12 apart; a line that does not fit wraps and all cards
    /// grow together.
    case row
    /// Stacked, 8 apart.
    case stack
}

/// Radio cards that behave as one radio group: one Tab stop, the arrow keys move and
/// select.
public struct RadioCardGroup<Value: Hashable>: View {
    /// One card of the group.
    public struct Option: Identifiable {
        public var value: Value
        public var title: String
        public var detail: String
        public var icon: Icon?
        public var tag: String?

        public var id: Value { value }

        public init(
            _ value: Value, _ title: String, detail: String, icon: Icon? = nil, tag: String? = nil
        ) {
            self.value = value
            self.title = title
            self.detail = detail
            self.icon = icon
            self.tag = tag
        }
    }

    let name: String
    @Binding var selection: Value
    let options: [Option]
    let layout: RadioCardLayout
    @Environment(\.isEnabled) private var isEnabled

    public init(
        _ name: String, selection: Binding<Value>, options: [Option],
        layout: RadioCardLayout = .stack
    ) {
        self.name = name
        self._selection = selection
        self.options = options
        self.layout = layout
    }

    public var body: some View {
        Group {
            switch layout {
            case .row:
                HStack(alignment: .top, spacing: Tokens.Space.sp12) { cards }
                    .environment(\.radioCardFillsHeight, true)
                    .fixedSize(horizontal: false, vertical: true)
            case .stack:
                VStack(alignment: .leading, spacing: Tokens.Space.sp8) { cards }
            }
        }
        .onKeyPress(keys: [.upArrow, .downArrow, .leftArrow, .rightArrow]) { press in
            let move: SegmentMove =
                press.key == .upArrow || press.key == .leftArrow ? .previous : .next
            let values = options.map(\.value)
            if let value = Segmented.step(
                values, enabled: values.map { _ in true }, from: selection, by: move)
            {
                selection = value
            }
            return .handled
        }
        // Assistive technology sees a radio group (5.7); each radio says its title and
        // description.
        .accessibilityRepresentation {
            Picker(name, selection: $selection) {
                ForEach(options) { option in
                    Text("\(option.title), \(option.detail)").tag(option.value)
                }
            }
            .pickerStyle(.radioGroup)
        }
    }

    /// Role and name: a radio group whose radios are the cards.
    public nonisolated static func descriptor(_ name: String) -> A11yDescriptor {
        A11yDescriptor(.radioGroup, name)
    }

    private var cards: some View {
        ForEach(options) { option in
            RadioCard(
                option.title, detail: option.detail, icon: option.icon, tag: option.tag,
                isSelected: option.value == selection
            ) {
                selection = option.value
            }
            .frame(maxWidth: layout == .row ? .infinity : nil, maxHeight: .infinity)
            // One Tab stop: only the selected card takes focus; arrows move from it.
            .modifier(Unfocusable(isOn: option.value != selection))
        }
    }
}
