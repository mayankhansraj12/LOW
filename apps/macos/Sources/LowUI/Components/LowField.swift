import SwiftUI

/// The heights of a text field (5.6).
public enum FieldSize: Hashable, Sendable {
    /// `input` high (32 [28]).
    case regular
    /// `control` high (28 [24]): search fields, fields in rows.
    case small
}

/// How a field's box is painted (5.6): fill `surface` and a 1 pt `border`; hovered,
/// `border_strong`; focused, `accent` and the focus ring; in error, `error`; disabled, no
/// fill and `text_disabled`; read-only, no fill and `border_subtle`.
public enum FieldLook {
    /// How far a trailing icon button reaches into the field's side padding, as the mockups
    /// draw it (`.field .ibtn { margin-right: -6px }`): its edge sits 4 from the field's.
    static let trailingButtonOffset: CGFloat = -6

    public static func appearance(state: ControlState, isReadOnly: Bool = false) -> Appearance {
        if !state.isEnabled {
            return Appearance(outline: .borderSubtle, foreground: .textDisabled)
        }
        if isReadOnly {
            return Appearance(outline: .borderSubtle, foreground: .text)
        }
        let outline: ColorRole =
            state.isError
            ? .error : state.isFocused ? .accent : state.isHovered ? .borderStrong : .border
        return Appearance(fill: .surface, outline: outline, foreground: .text)
    }

    /// Role, name and value (8.3): a text field, or a multi-line one; a secret's value is
    /// never exposed.
    public nonisolated static func descriptor(
        _ name: String, value: String, multiline: Bool = false, isSecret: Bool = false,
        isEnabled: Bool = true
    ) -> A11yDescriptor {
        A11yDescriptor(
            multiline ? .multilineTextField : .textField, name, value: isSecret ? "" : value,
            state: isEnabled ? [] : .disabled)
    }
}

/// The box of a field: height, side padding 10, radius `r.sm`, and its paint and ring.
struct FieldBox<Content: View>: View {
    let size: FieldSize
    let multiline: Bool
    let state: ControlState
    let isReadOnly: Bool
    let content: Content
    @Environment(\.look) private var look

    init(
        size: FieldSize, multiline: Bool = false, state: ControlState, isReadOnly: Bool = false,
        @ViewBuilder content: () -> Content
    ) {
        self.size = size
        self.multiline = multiline
        self.state = state
        self.isReadOnly = isReadOnly
        self.content = content()
    }

    var body: some View {
        let height = size == .regular ? look.size.input : look.size.control
        content
            .padding(.horizontal, 10)
            .padding(.vertical, multiline ? Tokens.Space.sp8 : 0)
            .frame(minHeight: height, maxHeight: multiline ? nil : height)
            .paint(
                FieldLook.appearance(state: state, isReadOnly: isReadOnly), corner: Tokens.Radius.sm
            )
            .focusRing(state.isFocused, corner: Tokens.Radius.sm)
    }
}

/// A field's label above it (`small` at weight 500, `text`, 6 away) and its help or error
/// below it (6 away): help in `small` `text_muted`; an error with the `error` icon 14 and
/// the text in `small` `error`.
struct FieldFrame<Field: View>: View {
    let label: String?
    let help: String?
    let error: String?
    let field: Field
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled

    init(label: String?, help: String?, error: String?, @ViewBuilder field: () -> Field) {
        self.label = label
        self.help = help
        self.error = error
        self.field = field()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
            if let label {
                Text(label)
                    .lowFont(.small, weight: .medium)
                    .foregroundStyle(look.color(isEnabled ? .text : .textDisabled))
                    .accessibilityHidden(true)
            }
            field
            if let error {
                HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp6) {
                    LowIcon(.error, size: .small)
                    Text(error).lowFont(.small)
                }
                .foregroundStyle(look.color(.error))
                .accessibilityElement(children: .combine)
            } else if let help {
                Text(help).lowFont(.small).foregroundStyle(look.color(.textMuted))
            }
        }
    }
}

/// A text field (ui-spec 5.6): `input` high (32 [28]), or `control` when small; fill
/// `surface`, 1 pt `border`; text in `ui`, placeholder in `text_muted`. An icon 14 may lead
/// it. Enter runs `onSubmit`; Esc restores the value it had when focus arrived.
public struct LowField: View {
    let name: String
    @Binding var text: String
    let placeholder: String
    let label: String?
    let help: String?
    let error: String?
    let icon: Icon?
    let size: FieldSize
    let multiline: Bool
    let isReadOnly: Bool
    let onSubmit: () -> Void
    @FocusState private var isFocused: Bool
    @State private var isHovered = false
    @State private var valueAtFocus = ""
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.previewInteraction) private var forced

    /// A field with its label above it; the label is its accessible name.
    public init(
        _ label: String, text: Binding<String>, placeholder: String = "", help: String? = nil,
        error: String? = nil, icon: Icon? = nil, size: FieldSize = .regular,
        multiline: Bool = false, isReadOnly: Bool = false, onSubmit: @escaping () -> Void = {}
    ) {
        self.init(
            name: label, text: text, placeholder: placeholder, label: label, help: help,
            error: error, icon: icon, size: size, multiline: multiline, isReadOnly: isReadOnly,
            onSubmit: onSubmit)
    }

    /// A field without a visible label, named for assistive technology.
    public init(
        name: String, text: Binding<String>, placeholder: String = "", help: String? = nil,
        error: String? = nil, icon: Icon? = nil, size: FieldSize = .regular,
        multiline: Bool = false, isReadOnly: Bool = false, onSubmit: @escaping () -> Void = {}
    ) {
        self.init(
            name: name, text: text, placeholder: placeholder, label: nil, help: help,
            error: error, icon: icon, size: size, multiline: multiline, isReadOnly: isReadOnly,
            onSubmit: onSubmit)
    }

    private init(
        name: String, text: Binding<String>, placeholder: String, label: String?,
        help: String?, error: String?, icon: Icon?, size: FieldSize, multiline: Bool,
        isReadOnly: Bool, onSubmit: @escaping () -> Void
    ) {
        self.name = name
        self._text = text
        self.placeholder = placeholder
        self.label = label
        self.help = help
        self.error = error
        self.icon = icon
        self.size = size
        self.multiline = multiline
        self.isReadOnly = isReadOnly
        self.onSubmit = onSubmit
    }

    public var body: some View {
        let state = ControlState(
            isHovered: isEnabled && (isHovered || forced.contains(.hover)),
            isFocused: isEnabled && !isReadOnly && (isFocused || forced.contains(.focused)),
            isEnabled: isEnabled, isError: error != nil)
        FieldFrame(label: label, help: help, error: error) {
            FieldBox(size: size, multiline: multiline, state: state, isReadOnly: isReadOnly) {
                HStack(spacing: Tokens.Space.sp6) {
                    if let icon {
                        LowIcon(icon, size: .small)
                            .foregroundStyle(look.color(isEnabled ? .textMuted : .textDisabled))
                    }
                    if isReadOnly {
                        Text(text)
                            .lowFont(.ui)
                            .lineLimit(multiline ? nil : 1)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    } else {
                        editor
                    }
                }
            }
            .onHover { isHovered = $0 }
        }
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder private var input: some View {
        if multiline {
            // At least 3 lines of 18 (5.6); it grows with its text.
            TextField("", text: $text, axis: .vertical).lineLimit(3...)
        } else {
            TextField("", text: $text).lineLimit(1)
        }
    }

    private var editor: some View {
        input
            .textFieldStyle(.plain)
            .lowFont(.ui)
            .foregroundStyle(look.color(isEnabled ? .text : .textDisabled))
            // The caret in `accent` where the system follows the tint; its width stays the
            // system's (3.6 asks for 2 pt).
            .tint(look.color(.accent))
            .focused($isFocused)
            .focusEffectDisabled()
            .background(alignment: multiline ? .topLeading : .leading) {
                if text.isEmpty {
                    Text(placeholder)
                        .lowFont(.ui)
                        .lineLimit(1)
                        .foregroundStyle(look.color(isEnabled ? .textMuted : .textDisabled))
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
            }
            .onSubmit(onSubmit)
            .onChange(of: isFocused) { _, focused in
                if focused { valueAtFocus = text }
            }
            .onExitCommand {
                text = valueAtFocus
            }
            .accessibility(LowField.descriptor(name, value: text, multiline: multiline))
    }

    /// Role, name and value (8.3): a text field, or a multi-line one, named by its label.
    public nonisolated static func descriptor(
        _ name: String, value: String, multiline: Bool = false
    )
        -> A11yDescriptor
    {
        FieldLook.descriptor(name, value: value, multiline: multiline)
    }
}

/// A search field (5.6): the `search` icon, `control` high. Esc clears it; Esc again
/// leaves it. A small `close` icon button clears it with the pointer.
public struct SearchField: View {
    let name: String
    @Binding var text: String
    let placeholder: String
    @FocusState private var isFocused: Bool
    @State private var isHovered = false
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.previewInteraction) private var forced

    /// - Parameters:
    ///   - name: the accessible name (`A11y.searchSessions`); also the placeholder unless
    ///     one is given.
    public init(_ name: String, text: Binding<String>, placeholder: String? = nil) {
        self.name = name
        self._text = text
        self.placeholder = placeholder ?? name
    }

    /// Role, name and value (8.3: the sidebar search is a text field "Search sessions").
    public nonisolated static func descriptor(_ name: String, value: String) -> A11yDescriptor {
        FieldLook.descriptor(name, value: value)
    }

    public var body: some View {
        let state = ControlState(
            isHovered: isEnabled && (isHovered || forced.contains(.hover)),
            isFocused: isEnabled && (isFocused || forced.contains(.focused)),
            isEnabled: isEnabled)
        FieldBox(size: .small, state: state) {
            HStack(spacing: Tokens.Space.sp6) {
                LowIcon(.search, size: .small)
                    .foregroundStyle(look.color(isEnabled ? .textMuted : .textDisabled))
                TextField("", text: $text)
                    .textFieldStyle(.plain)
                    .lowFont(.ui)
                    .foregroundStyle(look.color(isEnabled ? .text : .textDisabled))
                    .tint(look.color(.accent))
                    .focused($isFocused)
                    .focusEffectDisabled()
                    .background(alignment: .leading) {
                        if text.isEmpty {
                            Text(placeholder)
                                .lowFont(.ui)
                                .lineLimit(1)
                                .foregroundStyle(look.color(isEnabled ? .textMuted : .textDisabled))
                                .allowsHitTesting(false)
                                .accessibilityHidden(true)
                        }
                    }
                    .onExitCommand {
                        if text.isEmpty {
                            isFocused = false
                        } else {
                            text = ""
                        }
                    }
                    .accessibility(SearchField.descriptor(name, value: text))
                if !text.isEmpty {
                    IconButton(.close, name: "Clear", size: .small) { text = "" }
                        .padding(.trailing, FieldLook.trailingButtonOffset)
                }
            }
        }
        .onHover { isHovered = $0 }
    }
}

/// A number field (5.6): the value with its unit after it in `text_muted`. Up and Down
/// change it by 1, with Shift by 10. A value out of range is the error state, with the
/// range in the help text.
public struct NumberField: View {
    let label: String
    @Binding var value: Int
    let range: ClosedRange<Int>
    let unit: String
    let help: String?
    let onSubmit: () -> Void
    @State private var text: String
    @State private var valueAtFocus = ""
    @FocusState private var isFocused: Bool
    @State private var isHovered = false
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.previewInteraction) private var forced

    /// Enter runs `onSubmit`; Esc restores the value it had when focus arrived.
    public init(
        _ label: String, value: Binding<Int>, range: ClosedRange<Int>, unit: String,
        help: String? = nil, onSubmit: @escaping () -> Void = {}
    ) {
        self.label = label
        self._value = value
        self.range = range
        self.unit = unit
        self.help = help
        self.onSubmit = onSubmit
        self._text = State(initialValue: String(value.wrappedValue))
    }

    /// Role, name and value: a text field whose value is the number and its unit.
    public nonisolated static func descriptor(_ label: String, text: String, unit: String)
        -> A11yDescriptor
    {
        FieldLook.descriptor(label, value: text.isEmpty ? "" : "\(text) \(unit)")
    }

    /// The value after Up or Down, with or without Shift, kept in range.
    public nonisolated static func step(
        _ value: Int, up: Bool, shift: Bool, range: ClosedRange<Int>
    )
        -> Int
    {
        let next = value + (up ? 1 : -1) * (shift ? 10 : 1)
        return min(max(next, range.lowerBound), range.upperBound)
    }

    /// The error for a typed value: nil when it is a number in range, else the range.
    public nonisolated static func error(_ text: String, range: ClosedRange<Int>, unit: String)
        -> String?
    {
        if let n = Int(text.trimmingCharacters(in: .whitespaces)), range.contains(n) {
            return nil
        }
        return "\(range.lowerBound) to \(range.upperBound) \(unit)"
    }

    public var body: some View {
        let error = NumberField.error(text, range: range, unit: unit)
        let state = ControlState(
            isHovered: isEnabled && (isHovered || forced.contains(.hover)),
            isFocused: isEnabled && (isFocused || forced.contains(.focused)),
            isEnabled: isEnabled, isError: error != nil)
        FieldFrame(label: label, help: help, error: error) {
            FieldBox(size: .regular, state: state) {
                HStack(spacing: Tokens.Space.sp6) {
                    TextField("", text: $text)
                        .textFieldStyle(.plain)
                        .lowFont(.ui, tabular: true)
                        .fixedSize()
                        .foregroundStyle(look.color(isEnabled ? .text : .textDisabled))
                        .tint(look.color(.accent))
                        .focused($isFocused)
                        .focusEffectDisabled()
                        .onSubmit(onSubmit)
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
                            if let n = Int(new), range.contains(n) { value = n }
                        }
                        .accessibility(NumberField.descriptor(label, text: text, unit: unit))
                    Text(unit)
                        .lowFont(.ui)
                        .foregroundStyle(look.color(isEnabled ? .textMuted : .textDisabled))
                    Spacer(minLength: 0)
                }
            }
            .onHover { isHovered = $0 }
        }
        .onChange(of: value) { _, new in
            if Int(text) != new { text = String(new) }
        }
    }
}
