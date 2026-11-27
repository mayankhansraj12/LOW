import SwiftUI

/// Where a disclosure row's chevron sits: before the label (projects, the server log) or at
/// the row's right edge (tool rows).
public enum ChevronPlacement: Hashable, Sendable {
    case leading
    case trailing
}

/// A disclosure (ui-spec 5.14): a row that opens to show more below it. Its chevron is 12,
/// `chevron_right` closed and `chevron_down` open (the glyph is swapped, not rotated). The
/// content appears at once, fading in over `base_ms`. Enter or Space toggles it; Right
/// opens it and Left closes it. The open state belongs to the caller, which keeps it while
/// the session stays in memory.
public struct Disclosure<Label: View, Content: View>: View {
    @Binding var isExpanded: Bool
    let name: String
    let value: String
    let chevron: ChevronPlacement
    let label: Label
    let content: Content
    @Environment(\.look) private var look

    /// - Parameters:
    ///   - name: the accessible name ("Reasoning").
    ///   - value: the accessible value ("96 words").
    public init(
        isExpanded: Binding<Bool>, name: String, value: String = "",
        chevron: ChevronPlacement = .leading, @ViewBuilder label: () -> Label,
        @ViewBuilder content: () -> Content
    ) {
        self._isExpanded = isExpanded
        self.name = name
        self.value = value
        self.chevron = chevron
        self.label = label()
        self.content = content()
    }

    /// Role, name, value and state (8.3): an expandable button.
    public nonisolated static func descriptor(name: String, value: String, isExpanded: Bool)
        -> A11yDescriptor
    {
        A11yDescriptor(.button, name, value: value, state: isExpanded ? .expanded : .collapsed)
    }

    /// The chevron for a state.
    public nonisolated static func chevron(isExpanded: Bool) -> Icon {
        isExpanded ? .chevronDown : .chevronRight
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button {
                isExpanded.toggle()
            } label: {
                Interactive { state in
                    HStack(spacing: Tokens.Space.sp8) {
                        if chevron == .leading { chevronIcon }
                        label.frame(maxWidth: .infinity, alignment: .leading)
                        if chevron == .trailing { chevronIcon }
                    }
                    .frame(minHeight: look.size.row)
                    .contentShape(Rectangle())
                    .rowChrome(state)
                }
            }
            .buttonStyle(PressReporting())
            .focusEffectDisabled()
            .activatesOnEnter { isExpanded.toggle() }
            .onKeyPress(.rightArrow) {
                isExpanded = true
                return .handled
            }
            .onKeyPress(.leftArrow) {
                isExpanded = false
                return .handled
            }
            .accessibility(
                Disclosure.descriptor(name: name, value: value, isExpanded: isExpanded))
            if isExpanded {
                // Opening fades in over `base_ms`; closing leaves with the exit easing (3.8).
                content.transition(
                    .asymmetric(
                        insertion: .opacity.animation(look.animation(.base)),
                        removal: .opacity.animation(look.exitAnimation)))
            }
        }
    }

    private var chevronIcon: some View {
        LowIcon(Disclosure<Label, Content>.chevron(isExpanded: isExpanded), size: .mini)
            .foregroundStyle(look.color(.textMuted))
    }
}
