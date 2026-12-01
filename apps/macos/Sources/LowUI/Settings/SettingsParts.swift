import LowModels
import LowProtocol
import SwiftUI

// Pieces every Settings page uses: the page's head, group titles, the highlight search and
// the palette give a row, a row whose description is not plain text, a number field
// without a label of its own, and bindings that write through the model.

/// Lengths 6.4 states that have no token of their own.
enum SettingsMetrics {
    /// The intro under a page's title is at most 560 wide.
    static let introMaxWidth: CGFloat = 560
    /// A provider's row is 52 high.
    static let providerRow: CGFloat = 52
    /// A rule's row is 32 high.
    static let ruleRow: CGFloat = 32
}

/// A page's title in `title` type, and its one or two lines in `ui` `text_muted`, 4 below.
struct SettingsHead: View {
    let section: SettingsSection
    /// Keys are kept in credentials.toml, which the Providers intro names.
    var fileStore = false
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
            Text(section.title)
                .lowFont(.title)
                .foregroundStyle(look.color(.textStrong))
                .accessibilityAddTraits(.isHeader)
            if let intro = section.intro(fileStore: fileStore) {
                Text(intro)
                    .lowFont(.ui)
                    .foregroundStyle(look.color(.textMuted))
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: SettingsMetrics.introMaxWidth, alignment: .leading)
            }
        }
    }
}

/// The `subheading` title of a group of cards.
struct SettingsGroupTitle: View {
    let title: String
    @Environment(\.look) private var look

    init(_ title: String) {
        self.title = title
    }

    var body: some View {
        Text(title)
            .lowFont(.heading)
            .foregroundStyle(look.color(.textStrong))
            .accessibilityAddTraits(.isHeader)
    }
}

/// A line of `small` `text_muted`, as under a group's title.
struct SettingsNote: View {
    let text: String
    @Environment(\.look) private var look

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        // `Text(LocalizedStringKey)` sets `code` spans in the mono font.
        Text(LocalizedStringKey(text))
            .lowFont(.small)
            .foregroundStyle(look.color(.textMuted))
            .fixedSize(horizontal: false, vertical: true)
    }
}

extension View {
    /// A row that matches the search, or that the palette opened, takes the `accent_soft`
    /// layer for as long as the query stands (6.4).
    func settingsHighlight(_ isOn: Bool) -> some View {
        modifier(SettingsHighlight(isOn: isOn))
    }
}

/// The highlight's layer, for tests.
enum SettingsHighlightLook {
    static func layer(_ isOn: Bool) -> LayerRole? { isOn ? .accentSoft : nil }
}

private struct SettingsHighlight: ViewModifier {
    let isOn: Bool
    @Environment(\.look) private var look

    func body(content: Content) -> some View {
        content.background {
            if let layer = SettingsHighlightLook.layer(isOn) { look.layer(layer) }
        }
    }
}

/// A settings row (5.13) whose description is more than one plain line: at least 48 high,
/// padding 8 x 12, the label in `ui_medium` and the description 2 below it, the control 16
/// to the right.
struct SettingsDetailRow<Detail: View, Control: View>: View {
    let label: String
    let detail: Detail
    let control: Control
    @Environment(\.look) private var look

    init(
        _ label: String, @ViewBuilder detail: () -> Detail,
        @ViewBuilder control: () -> Control
    ) {
        self.label = label
        self.detail = detail()
        self.control = control()
    }

    var body: some View {
        HStack(spacing: Tokens.Space.sp16) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                Text(label).lowFont(.uiMedium).foregroundStyle(look.color(.text))
                detail
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            control
        }
        .padding(.vertical, Tokens.Space.sp8)
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(minHeight: look.scaled(48))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(label))
    }
}

/// A number field (5.6) for the right of a settings row, whose label names it: the value
/// with its unit after it in `text_muted`; Up and Down change it by 1, with Shift by 10; a
/// value out of range is the error state with the range below. `NumberField` draws its own
/// label above the field, which a row already shows at its left.
struct SettingsNumberField: View {
    let label: String
    @Binding var value: Int
    let range: ClosedRange<Int>
    let unit: String
    @State private var text: String
    @FocusState private var isFocused: Bool
    @State private var isHovered = false
    @State private var valueAtFocus = ""
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled

    init(label: String, value: Binding<Int>, range: ClosedRange<Int>, unit: String) {
        self.label = label
        self._value = value
        self.range = range
        self.unit = unit
        self._text = State(initialValue: String(value.wrappedValue))
    }

    var body: some View {
        let error = NumberField.error(text, range: range, unit: unit)
        let state = ControlState(
            isHovered: isEnabled && isHovered, isFocused: isEnabled && isFocused,
            isEnabled: isEnabled, isError: error != nil)
        FieldFrame(label: nil, help: nil, error: error) {
            FieldBox(size: .small, state: state) {
                HStack(spacing: Tokens.Space.sp6) {
                    TextField("", text: $text)
                        .textFieldStyle(.plain)
                        .lowFont(.ui, tabular: true)
                        .fixedSize()
                        .foregroundStyle(look.color(isEnabled ? .text : .textDisabled))
                        .tint(look.color(.accent))
                        .focused($isFocused)
                        .focusEffectDisabled()
                        .onChange(of: isFocused) { _, focused in
                            if focused { valueAtFocus = text }
                        }
                        .onExitCommand { text = valueAtFocus }
                        .onKeyPress(keys: [.upArrow, .downArrow]) { press in
                            let next = NumberField.step(
                                Int(text) ?? value, up: press.key == .upArrow,
                                shift: press.modifiers.contains(.shift), range: range)
                            text = String(next)
                            return .handled
                        }
                        .onChange(of: text) { _, new in
                            if let n = Int(new), range.contains(n), n != value { value = n }
                        }
                        .accessibility(NumberField.descriptor(label, text: text, unit: unit))
                    Text(unit)
                        .lowFont(.ui)
                        .foregroundStyle(look.color(isEnabled ? .textMuted : .textDisabled))
                }
            }
            .fixedSize()
            .onHover { isHovered = $0 }
        }
        .onChange(of: value) { _, new in
            if Int(text) != new { text = String(new) }
        }
    }
}

/// A field in the mono font for a permission rule (6.4: "a field (mono, placeholder
/// `bash(cargo test*)`)"), in the error state with the parser's message below it.
struct RuleField: View {
    let name: String
    @Binding var text: String
    let error: String?
    let onSubmit: () -> Void
    @FocusState private var isFocused: Bool
    @State private var isHovered = false
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        let state = ControlState(
            isHovered: isEnabled && isHovered, isFocused: isEnabled && isFocused,
            isEnabled: isEnabled, isError: error != nil)
        FieldFrame(label: nil, help: nil, error: error) {
            FieldBox(size: .small, state: state) {
                TextField("", text: $text)
                    .textFieldStyle(.plain)
                    .lowFont(.codeSmall)
                    .foregroundStyle(look.color(isEnabled ? .text : .textDisabled))
                    .tint(look.color(.accent))
                    .focused($isFocused)
                    .focusEffectDisabled()
                    .background(alignment: .leading) {
                        if text.isEmpty {
                            Text(SettingsCatalog.rulePlaceholder)
                                .lowFont(.codeSmall)
                                .foregroundStyle(look.color(.textMuted))
                                .allowsHitTesting(false)
                                .accessibilityHidden(true)
                        }
                    }
                    .onSubmit(onSubmit)
                    .accessibility(FieldLook.descriptor(name, value: text))
            }
            .onHover { isHovered = $0 }
        }
    }
}

// MARK: - Bindings

extension SettingsModel {
    /// The toggle of a catalog row.
    func toggleBinding(_ row: SettingRow) -> Binding<Bool> {
        Binding(
            get: { self.isOn(row) },
            set: { on in Task { await self.toggle(row, on) } })
    }

    /// The selection of a segmented control or picker of a catalog row.
    func choiceBinding(_ row: SettingRow) -> Binding<JSONValue> {
        Binding(
            get: { self.current(row) ?? .null },
            set: { value in Task { await self.change(row, to: value) } })
    }

    /// The value of a number row.
    func numberBinding(_ key: String) -> Binding<Int> {
        Binding(
            get: { self.int(key) ?? SettingsCatalog.row(key)?.defaultValue?.intValue ?? 0 },
            set: { n in Task { await self.set(key, .number(Double(n))) } })
    }
}

extension SettingRow {
    /// The label of the choice a value is; a value that is no choice shows as it is, and no
    /// value as the first choice.
    func label(of value: JSONValue?) -> String {
        if let choice = choices.first(where: { $0.value == (value ?? .null) }) {
            return choice.label
        }
        return value?.stringValue ?? choices.first?.label ?? ""
    }
}
