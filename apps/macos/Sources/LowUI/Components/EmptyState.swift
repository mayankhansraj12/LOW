import SwiftUI

/// A button of an empty state.
public struct EmptyStateAction {
    public var label: String
    public var action: () -> Void

    public init(_ label: String, action: @escaping () -> Void) {
        self.label = label
        self.action = action
    }
}

/// An empty state (ui-spec 5.16), centred in its region: an optional icon 20 in
/// `text_muted`; a title in `subheading` `text_strong`; one or two lines in `ui`
/// `text_muted`, at most 360 wide; up to two buttons, at most one primary. 8 between icon
/// and title, 4 between title and text, 16 before the buttons. Section 6.12 lists every
/// empty state and its words.
public struct EmptyState: View {
    let title: String
    let message: String?
    let icon: Icon?
    let primary: EmptyStateAction?
    let secondary: EmptyStateAction?
    @Environment(\.look) private var look

    public init(
        _ title: String, message: String? = nil, icon: Icon? = nil,
        primary: EmptyStateAction? = nil, secondary: EmptyStateAction? = nil
    ) {
        self.title = title
        self.message = message
        self.icon = icon
        self.primary = primary
        self.secondary = secondary
    }

    /// The widest the text runs.
    public static let textWidth: CGFloat = 360

    /// Role, name and value: a group named by its title, its text the value; its buttons
    /// are read on their own.
    public nonisolated static func descriptor(_ title: String, message: String?) -> A11yDescriptor {
        A11yDescriptor(.group, title, value: message ?? "")
    }

    public var body: some View {
        VStack(spacing: 0) {
            if let icon {
                LowIcon(icon, size: .large)
                    .foregroundStyle(look.color(.textMuted))
                    .padding(.bottom, Tokens.Space.sp8)
            }
            Text(title)
                .lowFont(.subheading)
                .foregroundStyle(look.color(.textStrong))
                .multilineTextAlignment(.center)
                .accessibilityAddTraits(.isHeader)
            if let message {
                Text(message)
                    .lowFont(.ui)
                    .foregroundStyle(look.color(.textMuted))
                    .multilineTextAlignment(.center)
                    .lineLimit(2)
                    .frame(maxWidth: EmptyState.textWidth)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, Tokens.Space.sp4)
            }
            if primary != nil || secondary != nil {
                HStack(spacing: Tokens.Space.sp8) {
                    if let secondary {
                        LowButton(secondary.label, action: secondary.action)
                    }
                    if let primary {
                        LowButton(primary.label, variant: .primary, action: primary.action)
                    }
                }
                .padding(.top, Tokens.Space.sp16)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibility(EmptyState.descriptor(title, message: message), grouping: .contain)
    }
}
