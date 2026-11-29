import SwiftUI

/// Where a disclosure row's chevron sits: before the label (projects, the server log) or at
/// the row's right edge (tool rows).
public enum ChevronPlacement: Hashable, Sendable {
    case leading
    case trailing
}

/// A disclosure (ui-spec 5.14): a row that opens to show more below it. Its chevron is 12,
/// `chevron_right`, turned 90 degrees while open over `fast_ms`; the content reveals by
/// height and opacity over `base_ms` on `enter`, and folds the same way (3.8, 1.7 #4); at
/// once in the reduced tier. Enter or Space toggles it; Right opens it and Left closes it.
/// The open state belongs to the caller, which keeps it while the session stays in memory.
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

    /// The chevron's turn for a state, in degrees: `chevron_right` at 0, pointing down at 90.
    public nonisolated static func chevronAngle(isExpanded: Bool) -> Double {
        isExpanded ? 90 : 0
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button {
                set(!isExpanded)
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
            .activatesOnEnter { set(!isExpanded) }
            .onKeyPress(.rightArrow) {
                set(true)
                return .handled
            }
            .onKeyPress(.leftArrow) {
                set(false)
                return .handled
            }
            .accessibility(
                Disclosure.descriptor(name: name, value: value, isExpanded: isExpanded))
            if isExpanded {
                content.transition(.reveal)
            }
        }
    }

    private func set(_ open: Bool) {
        guard open != isExpanded else { return }
        withAnimation(look.animation(.base)) { isExpanded = open }
    }

    private var chevronIcon: some View {
        DisclosureChevron(isOpen: isExpanded)
    }
}

/// A disclosure's chevron (5.14): `chevron_right` 12 in `text_muted` (or the colour around
/// it, `inherit`), turned 90 degrees while open over `fast_ms` (1.7 #4).
public struct DisclosureChevron: View {
    let isOpen: Bool
    let inherit: Bool
    @Environment(\.look) private var look

    public init(isOpen: Bool, inherit: Bool = false) {
        self.isOpen = isOpen
        self.inherit = inherit
    }

    public var body: some View {
        let icon = LowIcon(.chevronRight, size: .mini)
            .rotationEffect(
                .degrees(Disclosure<EmptyView, EmptyView>.chevronAngle(isExpanded: isOpen))
            )
            .animation(look.animation(.fast), value: isOpen)
        if inherit {
            icon
        } else {
            icon.foregroundStyle(look.color(.textMuted))
        }
    }
}

/// Content that reveals from its top edge down, by height and opacity, as the space it
/// takes grows (1.7 #4). Run it inside the animation that changes the layout, so the
/// reveal and the rows moving below it keep step.
struct Reveal: ViewModifier, @preconcurrency Animatable {
    var progress: CGFloat

    var animatableData: CGFloat {
        get { progress }
        set { progress = newValue }
    }

    func body(content: Content) -> some View {
        content
            .opacity(Double(min(max(progress, 0), 1)))
            .mask(alignment: .top) {
                GeometryReader { geometry in
                    Rectangle().frame(height: max(0, geometry.size.height * progress))
                }
            }
    }
}

extension AnyTransition {
    /// Reveals by height and opacity from the top, and folds back the same way.
    static var reveal: AnyTransition {
        .modifier(active: Reveal(progress: 0), identity: Reveal(progress: 1))
    }
}
