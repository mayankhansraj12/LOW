import SwiftUI

/// The kinds of banner (ui-spec 5.15), in the order they outrank each other.
public enum BannerKind: Int, Hashable, Sendable, CaseIterable, Comparable {
    case neutral
    case warning
    case error

    public static func < (a: BannerKind, b: BannerKind) -> Bool { a.rawValue < b.rawValue }

    /// The fill: `surface`, or the `warning_soft` and `error_soft` layers over
    /// `background`.
    public var fill: (base: ColorRole, layer: LayerRole?) {
        switch self {
        case .neutral: (.surface, nil)
        case .warning: (.background, .warningSoft)
        case .error: (.background, .errorSoft)
        }
    }

    /// The icon and its colour.
    public var icon: (icon: Icon, role: ColorRole) {
        switch self {
        case .neutral: (.info, .textMuted)
        case .warning: (.alert, .warning)
        case .error: (.error, .error)
        }
    }
}

/// A button of a banner.
public struct BannerAction {
    public var label: String
    public var action: () -> Void

    public init(_ label: String, action: @escaping () -> Void) {
        self.label = label
        self.action = action
    }
}

/// A banner (ui-spec 5.15): a condition that lasts and affects what the user can do. A
/// strip at least 36 high, padding 6 x 12, text in `ui`: an icon 16, one or two lines of
/// text, at the right up to two small buttons and, when it can be dismissed, a small
/// `close` button; a `border_subtle` line below. App banners span the window under the
/// title bar; session banners the chat area under the header. One of each at most is
/// shown; `Banner.shown` picks it.
public struct Banner: View {
    let text: String
    let kind: BannerKind
    let actions: [BannerAction]
    let onClose: (() -> Void)?
    @Environment(\.look) private var look

    public init(
        _ text: String, kind: BannerKind = .neutral, actions: [BannerAction] = [],
        onClose: (() -> Void)? = nil
    ) {
        self.text = text
        self.kind = kind
        self.actions = Array(actions.prefix(2))
        self.onClose = onClose
    }

    /// Which of the waiting banners is shown: an error outranks a warning, which outranks a
    /// neutral banner; among equals, the first.
    public nonisolated static func shown(_ kinds: [BannerKind]) -> Int? {
        kinds.indices.max { a, b in kinds[a] < kinds[b] || (kinds[a] == kinds[b] && a > b) }
    }

    /// Role and name (8.3): an alert for errors and warnings, else a status; its name is
    /// its text.
    public nonisolated static func descriptor(_ text: String, kind: BannerKind) -> A11yDescriptor {
        A11yDescriptor(kind == .neutral ? .status : .alert, A11y.text(text))
    }

    public var body: some View {
        let icon = kind.icon
        let fill = kind.fill
        HStack(spacing: Tokens.Space.sp8) {
            LowIcon(icon.icon).foregroundStyle(look.color(icon.role))
            Text(text)
                .lowFont(.ui)
                .foregroundStyle(look.color(.text))
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibility(Banner.descriptor(text, kind: kind), grouping: .combine)
            if !actions.isEmpty || onClose != nil {
                HStack(spacing: Tokens.Space.sp6) {
                    ForEach(Array(actions.enumerated()), id: \.offset) { _, action in
                        LowButton(action.label, size: .small, action: action.action)
                    }
                    if let onClose {
                        IconButton(.close, name: ToastView.closeName, size: .small, action: onClose)
                    }
                }
            }
        }
        .padding(.vertical, Tokens.Space.sp6)
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(maxWidth: .infinity, minHeight: look.scaled(36), alignment: .leading)
        .background {
            ZStack {
                look.color(fill.base)
                if let layer = fill.layer { look.layer(layer) }
            }
        }
        .overlay(alignment: .bottom) {
            Rectangle().fill(look.color(.borderSubtle)).frame(height: Tokens.Stroke.hairline)
        }
    }
}
