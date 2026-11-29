import SwiftUI

/// One choice of a segmented control.
public struct Segment<Value: Hashable>: Identifiable {
    public var value: Value
    public var label: String
    /// An icon 14 before the label.
    public var icon: Icon?
    /// A count after the label, in `micro` `text_muted`.
    public var count: Int?
    public var isEnabled: Bool

    public var id: Value { value }

    public init(
        _ value: Value, _ label: String, icon: Icon? = nil, count: Int? = nil,
        isEnabled: Bool = true
    ) {
        self.value = value
        self.label = label
        self.icon = icon
        self.count = count
        self.isEnabled = isEnabled
    }
}

/// A segmented control (ui-spec 5.4): two to four choices of which one is on, used for the
/// Rich | Terminal switch and the model manager's views. It is one Tab stop; Left and Right
/// move the selection and apply it at once, Home and End go to the ends. Assistive
/// technology sees a radio group.
///
///     Segmented(A11y.view, selection: $mode, segments: [
///         Segment(.rich, A11y.rich, icon: .chat), Segment(.terminal, A11y.terminal, icon: .terminal),
///     ])
public struct Segmented<Value: Hashable>: View {
    let name: String
    @Binding var selection: Value
    let segments: [Segment<Value>]
    @State private var hovered: Value?
    @FocusState private var isFocused: Bool
    @Namespace private var namespace
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.previewInteraction) private var forced

    public init(_ name: String, selection: Binding<Value>, segments: [Segment<Value>]) {
        self.name = name
        self._selection = selection
        self.segments = segments
    }

    /// How a segment's label is painted (5.4): `text_strong` on `overlay` with a 1 pt
    /// `border` outline when selected; `text_muted`, or `text` when hovered, otherwise.
    public static func appearance(isSelected: Bool, isHovered: Bool, isEnabled: Bool)
        -> Appearance
    {
        guard isEnabled else {
            // Disabled (5.1): no fill and a `border_subtle` outline, so the selection still
            // shows.
            return Appearance(outline: isSelected ? .borderSubtle : nil, foreground: .textDisabled)
        }
        if isSelected {
            return Appearance(fill: .overlay, outline: .border, foreground: .textStrong)
        }
        return Appearance(foreground: isHovered ? .text : .textMuted)
    }

    /// The radio group and its radios (8.3): the group's name, and each segment's label,
    /// checked when it is the selection.
    public nonisolated static func descriptor(
        name: String, labels: [String], selected: Int?
    ) -> (group: A11yDescriptor, segments: [A11yDescriptor]) {
        let value = selected.flatMap { labels.indices.contains($0) ? labels[$0] : nil } ?? ""
        return (
            A11yDescriptor(.radioGroup, name, value: value),
            labels.enumerated().map { i, label in
                A11yDescriptor(.radio, label, state: i == selected ? .checked : [])
            }
        )
    }

    /// The value Left, Right, Home or End moves to from the current one: the next enabled
    /// segment, or nil at the end.
    public nonisolated static func step(
        _ values: [Value], enabled: [Bool], from current: Value, by move: SegmentMove
    ) -> Value? {
        let usable = values.indices.filter { enabled[$0] }
        guard !usable.isEmpty else { return nil }
        let here = values.firstIndex(of: current)
        let target: Int? =
            switch move {
            case .first: usable.first
            case .last: usable.last
            case .next: usable.first { $0 > (here ?? -1) }
            case .previous: usable.last { $0 < (here ?? values.count) }
            }
        return target.map { values[$0] }
    }

    public var body: some View {
        let focused = isEnabled && (isFocused || forced.contains(.focused))
        HStack(spacing: Tokens.Space.sp2) {
            ForEach(segments) { segment in
                segmentView(segment)
            }
        }
        .padding(Tokens.Stroke.hairline + Tokens.Space.sp2)
        .frame(height: look.size.control)
        .background {
            let shape = RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
            shape.fill(look.color(.surface))
            shape.strokeBorder(look.color(.borderSubtle), lineWidth: Tokens.Stroke.hairline)
        }
        .focusRing(focused, corner: Tokens.Radius.sm)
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
            if let value = Segmented.step(
                segments.map(\.value), enabled: segments.map(\.isEnabled), from: selection,
                by: move)
            {
                select(value)
            }
            return .handled
        }
        .accessibilityRepresentation {
            Picker(name, selection: $selection) {
                ForEach(segments) { segment in
                    Text(segment.label).tag(segment.value)
                }
            }
            .pickerStyle(.radioGroup)
        }
    }

    private func segmentView(_ segment: Segment<Value>) -> some View {
        let selected = segment.value == selection
        let enabled = isEnabled && segment.isEnabled
        let hovered = enabled && (hovered == segment.value || forced.contains(.hover) && !selected)
        let a = Segmented.appearance(isSelected: selected, isHovered: hovered, isEnabled: enabled)
        return HStack(spacing: Tokens.Space.sp6) {
            if let icon = segment.icon {
                LowIcon(icon, size: .small)
            }
            Text(segment.label).lowFont(.small, weight: .medium).lineLimit(1)
            if let count = segment.count {
                Text(String(count))
                    .lowFont(.micro, tabular: true)
                    .foregroundStyle(look.color(enabled ? .textMuted : .textDisabled))
            }
        }
        .padding(.horizontal, Tokens.Space.sp8)
        .frame(height: look.size.control - 6)
        .foregroundStyle(look.color(a.foreground))
        .background {
            if selected {
                AppearanceBackground(appearance: a, corner: Tokens.Radius.xs)
                    .matchedGeometryEffect(id: "selected", in: namespace)
            }
        }
        .hitTarget(width: look.fixed.hitMin, height: look.size.control - 6, look: look)
        .onHover { inside in
            if inside {
                self.hovered = segment.value
            } else if self.hovered == segment.value {
                self.hovered = nil
            }
        }
        .onTapGesture {
            if enabled { select(segment.value) }
        }
    }

    private func select(_ value: Value) {
        // The thumb slides to the new segment on `snappy` (1.7 #3).
        withAnimation(look.spring(.snappy)) { selection = value }
    }
}

/// A move of the arrow keys in a segmented control or a tab bar.
public enum SegmentMove: Hashable, Sendable {
    case previous
    case next
    case first
    case last
}
