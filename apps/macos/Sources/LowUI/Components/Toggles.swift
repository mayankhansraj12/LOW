import SwiftUI

/// How a toggle, checkbox or radio is painted (ui-spec 5.7): the box or track, and the
/// knob, glyph or dot inside it.
public struct ToggleAppearance: Hashable, Sendable {
    public var fill: ColorRole?
    public var outline: ColorRole?
    /// The knob of a toggle, the glyph of a checkbox, the dot of a radio; nil when none.
    public var mark: ColorRole?
}

/// A toggle (5.7): a switch 32 x 18. Off, a 1 pt `border_strong` outline and a 12 knob in
/// `text_muted` at the left; on, `accent` with the knob in `on_accent` at the right. The
/// label follows at 8 in `ui`; clicking it changes the toggle. Space changes it.
public struct LowToggle: View {
    let label: String
    @Binding var isOn: Bool
    let labelHidden: Bool
    @Environment(\.look) private var look

    /// - Parameter labelHidden: the label is only the accessible name, as in a settings
    ///   row whose own label names the toggle.
    public init(_ label: String, isOn: Binding<Bool>, labelHidden: Bool = false) {
        self.label = label
        self._isOn = isOn
        self.labelHidden = labelHidden
    }

    /// The track and knob in a state.
    public static func appearance(isOn: Bool, state: ControlState) -> ToggleAppearance {
        guard state.isEnabled else {
            return ToggleAppearance(fill: nil, outline: .borderSubtle, mark: .textDisabled)
        }
        if isOn {
            return ToggleAppearance(
                fill: state.isHovered ? .accentHover : .accent, outline: nil, mark: .onAccent)
        }
        return ToggleAppearance(
            fill: nil, outline: .borderStrong, mark: state.isHovered ? .text : .textMuted)
    }

    /// Role, name and state (8.3).
    public nonisolated static func descriptor(_ label: String, isOn: Bool) -> A11yDescriptor {
        A11yDescriptor(.toggle, label, state: isOn ? .checked : [])
    }

    public var body: some View {
        Button {
            isOn.toggle()
        } label: {
            Interactive { state in
                HStack(spacing: Tokens.Space.sp8) {
                    track(state)
                    if !labelHidden {
                        Text(label).lowFont(.ui).foregroundStyle(
                            look.color(state.isEnabled ? .text : .textDisabled))
                    }
                }
                .hitTarget(
                    width: labelHidden ? look.scaled(32) : look.fixed.hitMin,
                    height: look.scaled(18), look: look)
            }
        }
        .buttonStyle(PressReporting())
        .focusEffectDisabled()
        .activatesOnEnter { isOn.toggle() }
        .accessibilityRepresentation {
            Toggle(label, isOn: $isOn).toggleStyle(.switch)
        }
    }

    private func track(_ state: ControlState) -> some View {
        let a = LowToggle.appearance(isOn: isOn, state: state)
        let height = look.scaled(18)
        let knob = look.scaled(12)
        let inset = Tokens.Stroke.hairline + Tokens.Space.sp2
        let shape = Capsule()
        return ZStack(alignment: isOn ? .trailing : .leading) {
            shape.fill(a.fill.map { look.color($0) } ?? .clear)
            if let outline = a.outline {
                shape.strokeBorder(look.color(outline), lineWidth: Tokens.Stroke.hairline)
            }
            Circle()
                .fill(look.color(a.mark ?? .textMuted))
                .frame(width: knob, height: knob)
                .padding(.horizontal, inset)
        }
        .frame(width: look.scaled(32), height: height)
        // The knob slides and the track's colour follows, on `snappy` (1.7 #3).
        .animation(look.spring(.snappy), value: isOn)
        .focusRing(state.isFocused, corner: height / 2)
    }
}

/// A checkbox (5.7): 16 x 16, `r.xs`. Checked, `accent` with the `check` glyph in
/// `on_accent`; mixed, the `dash` glyph. The label follows at 8 in `ui`.
public struct Checkbox: View {
    let label: String
    @Binding var isOn: Bool
    let isMixed: Bool
    let labelHidden: Bool
    @Environment(\.look) private var look

    public init(
        _ label: String, isOn: Binding<Bool>, isMixed: Bool = false, labelHidden: Bool = false
    ) {
        self.label = label
        self._isOn = isOn
        self.isMixed = isMixed
        self.labelHidden = labelHidden
    }

    /// The box and glyph in a state.
    public static func appearance(isOn: Bool, isMixed: Bool, state: ControlState)
        -> ToggleAppearance
    {
        let checked = isOn || isMixed
        guard state.isEnabled else {
            return ToggleAppearance(
                fill: nil, outline: .borderSubtle, mark: checked ? .textDisabled : nil)
        }
        if checked {
            return ToggleAppearance(
                fill: .accent, outline: state.isHovered ? .textMuted : nil, mark: .onAccent)
        }
        return ToggleAppearance(
            fill: nil, outline: state.isHovered ? .textMuted : .borderStrong, mark: nil)
    }

    /// Role, name and state (8.3: "Mark as reviewed", checked).
    public nonisolated static func descriptor(_ label: String, isOn: Bool, isMixed: Bool = false)
        -> A11yDescriptor
    {
        A11yDescriptor(.checkbox, label, state: isMixed ? .mixed : isOn ? .checked : [])
    }

    public var body: some View {
        let button = Button {
            isOn.toggle()
        } label: {
            Interactive { state in
                HStack(spacing: Tokens.Space.sp8) {
                    box(state)
                    if !labelHidden {
                        Text(label).lowFont(.ui).foregroundStyle(
                            look.color(state.isEnabled ? .text : .textDisabled))
                    }
                }
                .hitTarget(
                    width: labelHidden ? look.scaled(16) : look.fixed.hitMin,
                    height: look.scaled(16), look: look)
            }
        }
        .buttonStyle(PressReporting())
        .focusEffectDisabled()
        .activatesOnEnter { isOn.toggle() }
        // Assistive technology sees a checkbox (8.3); the mixed state has no checkbox of
        // its own in SwiftUI, so it keeps the descriptor's value.
        if isMixed {
            button.accessibility(Checkbox.descriptor(label, isOn: isOn, isMixed: true))
        } else {
            button.accessibilityRepresentation {
                Toggle(label, isOn: $isOn).toggleStyle(.checkbox)
            }
        }
    }

    private func box(_ state: ControlState) -> some View {
        let a = Checkbox.appearance(isOn: isOn, isMixed: isMixed, state: state)
        let side = look.scaled(16)
        let shape = RoundedRectangle(cornerRadius: Tokens.Radius.xs, style: .continuous)
        return ZStack {
            shape.fill(a.fill.map { look.color($0) } ?? .clear)
            if let outline = a.outline {
                shape.strokeBorder(look.color(outline), lineWidth: Tokens.Stroke.hairline)
            }
            if let mark = a.mark {
                LowGlyph(isMixed ? .dash : .check).foregroundStyle(look.color(mark))
            }
        }
        .frame(width: side, height: side)
        .focusRing(state.isFocused, corner: Tokens.Radius.xs)
    }
}

/// A radio (5.7): a 16 circle. Selected, a 1 pt `accent` outline and a 10 dot of `accent`.
/// It draws the mark only; a radio group, a radio card or a list row is the target.
public struct Radio: View {
    let isOn: Bool
    let state: ControlState
    @Environment(\.look) private var look

    public init(isOn: Bool, state: ControlState = .normal) {
        self.isOn = isOn
        self.state = state
    }

    /// The circle and dot in a state.
    public static func appearance(isOn: Bool, state: ControlState) -> ToggleAppearance {
        guard state.isEnabled else {
            return ToggleAppearance(
                fill: nil, outline: .borderSubtle, mark: isOn ? .textDisabled : nil)
        }
        if isOn {
            return ToggleAppearance(
                fill: nil, outline: state.isHovered ? .textMuted : .accent, mark: .accent)
        }
        return ToggleAppearance(
            fill: nil, outline: state.isHovered ? .textMuted : .borderStrong, mark: nil)
    }

    public var body: some View {
        let a = Radio.appearance(isOn: isOn, state: state)
        let side = look.scaled(16)
        ZStack {
            if let outline = a.outline {
                Circle().strokeBorder(look.color(outline), lineWidth: Tokens.Stroke.hairline)
            }
            if let mark = a.mark {
                Circle().fill(look.color(mark)).frame(
                    width: look.scaled(10), height: look.scaled(10))
            }
        }
        .frame(width: side, height: side)
        .focusRing(state.isFocused, corner: side / 2)
        .accessibilityHidden(true)
    }
}

/// A group of radios (5.7), one Tab stop: the arrow keys move and select. Each option is a
/// radio and its label at 8, in `ui`; options are stacked 8 apart.
public struct RadioGroup<Value: Hashable>: View {
    let name: String
    @Binding var selection: Value
    let options: [(value: Value, label: String)]
    @State private var hovered: Value?
    @FocusState private var isFocused: Bool
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.previewInteraction) private var forced

    public init(_ name: String, selection: Binding<Value>, options: [(Value, String)]) {
        self.name = name
        self._selection = selection
        self.options = options.map { (value: $0.0, label: $0.1) }
    }

    /// The radio group and its radios (8.3).
    public nonisolated static func descriptor(name: String, labels: [String], selected: Int?)
        -> (group: A11yDescriptor, radios: [A11yDescriptor])
    {
        let described = Segmented<Int>.descriptor(name: name, labels: labels, selected: selected)
        return (described.group, described.segments)
    }

    public var body: some View {
        let focused = isEnabled && (isFocused || forced.contains(.focused))
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            ForEach(options, id: \.value) { option in
                let on = option.value == selection
                let state = ControlState(
                    isHovered: isEnabled && (hovered == option.value || forced.contains(.hover)),
                    isFocused: focused && on, isEnabled: isEnabled)
                HStack(spacing: Tokens.Space.sp8) {
                    Radio(isOn: on, state: state)
                    Text(option.label).lowFont(.ui).foregroundStyle(
                        look.color(isEnabled ? .text : .textDisabled))
                }
                .hitTarget(width: look.fixed.hitMin, height: look.scaled(16), look: look)
                .onHover { inside in
                    if inside {
                        hovered = option.value
                    } else if hovered == option.value {
                        hovered = nil
                    }
                }
                .onTapGesture {
                    if isEnabled { selection = option.value }
                }
            }
        }
        .focusable(isEnabled, interactions: .activate)
        .focused($isFocused)
        .focusEffectDisabled()
        .onKeyPress(keys: [.upArrow, .downArrow, .leftArrow, .rightArrow, .home, .end]) { press in
            let move: SegmentMove =
                switch press.key {
                case .upArrow, .leftArrow: .previous
                case .downArrow, .rightArrow: .next
                case .home: .first
                default: .last
                }
            let values = options.map(\.value)
            if let value = Segmented.step(
                values, enabled: values.map { _ in true }, from: selection, by: move)
            {
                selection = value
            }
            return .handled
        }
        .accessibilityRepresentation {
            Picker(name, selection: $selection) {
                ForEach(options, id: \.value) { option in
                    Text(option.label).tag(option.value)
                }
            }
            .pickerStyle(.radioGroup)
        }
    }
}
