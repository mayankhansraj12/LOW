import LowModels
import LowProtocol
import SwiftUI

/// The kinds of toast (ui-spec 5.15), by their icon.
public enum ToastKind: Hashable, Sendable, CaseIterable {
    case info
    case success
    case warning
    case error

    /// The icon and its colour: `info` in `text_muted`, `check` in `success`, `alert` in
    /// `warning`, `error` in `error`.
    public var icon: (icon: Icon, role: ColorRole) {
        switch self {
        case .info: (.info, .textMuted)
        case .success: (.check, .success)
        case .warning: (.alert, .warning)
        case .error: (.error, .error)
        }
    }

    /// An error stays until it is closed; any other toast for `Tokens.Motion.toastMs`, and
    /// longer while the pointer is on it.
    public var staysUntilClosed: Bool { self == .error }

    /// The kind of a toast of the app model.
    public init(_ level: Level) {
        switch level {
        case .warn: self = .warning
        case .error: self = .error
        case .info, .unknown: self = .info
        }
    }
}

/// One toast: what it says and the one action it may offer.
public struct ToastContent: Identifiable {
    public var id: Int
    public var title: String
    /// At most three lines.
    public var message: String?
    public var kind: ToastKind
    /// At most one small ghost button.
    public var actionLabel: String?
    public var action: (() -> Void)?

    public init(
        id: Int, title: String, message: String? = nil, kind: ToastKind = .info,
        actionLabel: String? = nil, action: (() -> Void)? = nil
    ) {
        self.id = id
        self.title = title
        self.message = message
        self.kind = kind
        self.actionLabel = actionLabel
        self.action = action
    }

    /// A toast of the app model: its text is the title.
    public init(_ toast: Toast) {
        self.init(id: toast.id, title: toast.text, kind: ToastKind(toast.level))
    }
}

/// A toast (ui-spec 5.15): something happened elsewhere and the user may want to act. 360
/// wide, padding 10 10 10 12, radius `r.lg`, fill `overlay`, 1 pt `border`, the `overlay`
/// shadow. Its icon 16, then a title in `ui_strong` `text_strong` over at most three lines
/// in `small` `text_muted`, then at most one small ghost button, then a small `close`
/// button. Toasts never take keyboard focus; their action is also in the command palette.
public struct ToastView: View {
    let toast: ToastContent
    let onClose: () -> Void
    let onHover: (Bool) -> Void
    @Environment(\.look) private var look

    public init(
        _ toast: ToastContent, onClose: @escaping () -> Void,
        onHover: @escaping (Bool) -> Void = { _ in }
    ) {
        self.toast = toast
        self.onClose = onClose
        self.onHover = onHover
    }

    /// The name of the close button.
    public nonisolated static let closeName = "Close"

    /// Role and name (8.3): an alert for errors and warnings, else a status; its name is
    /// its text.
    public nonisolated static func descriptor(title: String, message: String?, kind: ToastKind)
        -> A11yDescriptor
    {
        let text = [title, message ?? ""].filter { !$0.isEmpty }.joined(separator: ". ")
        let role: A11yRole = kind == .error || kind == .warning ? .alert : .status
        return A11yDescriptor(role, A11y.text(text))
    }

    public var body: some View {
        let icon = toast.kind.icon
        HStack(alignment: .top, spacing: 10) {
            LowIcon(icon.icon).foregroundStyle(look.color(icon.role)).lineBox(.uiStrong)
            VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                Text(toast.title)
                    .lowFont(.uiStrong)
                    .foregroundStyle(look.color(.textStrong))
                    .fixedSize(horizontal: false, vertical: true)
                if let message = toast.message {
                    Text(message)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                        .lineLimit(Tokens.Limits.toastLines)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibility(
                ToastView.descriptor(title: toast.title, message: toast.message, kind: toast.kind),
                grouping: .combine)
            if let label = toast.actionLabel, let action = toast.action {
                LowButton(label, variant: .ghost, size: .small, action: action)
                    .focusable(false)
            }
            IconButton(.close, name: ToastView.closeName, size: .small, action: onClose)
                .focusable(false)
        }
        .padding(.top, 10)
        .padding(.trailing, 10)
        .padding(.bottom, 10)
        .padding(.leading, Tokens.Space.sp12)
        .frame(width: Tokens.Layout.toastW)
        .floatingSurface(.overlay, corner: Tokens.Radius.lg)
        .onHover(perform: onHover)
    }
}

/// The toasts of a window (5.15, 4.3): at the bottom right, 16 from the edges, 8 apart,
/// newest lowest, three at most; a fourth removes the oldest.
public struct ToastStack: View {
    let toasts: [ToastContent]
    let onClose: (Int) -> Void
    let onHover: (Int, Bool) -> Void
    @Environment(\.look) private var look

    public init(
        _ toasts: [ToastContent], onClose: @escaping (Int) -> Void,
        onHover: @escaping (Int, Bool) -> Void = { _, _ in }
    ) {
        self.toasts = toasts
        self.onClose = onClose
        self.onHover = onHover
    }

    /// The toasts shown, oldest first: the newest three.
    public nonisolated static func shown<T>(_ toasts: [T]) -> [T] {
        Array(toasts.suffix(Tokens.Layout.toastMax))
    }

    /// How far a toast slides in from the right (plan-frontier 1.7 #15).
    static let slide: CGFloat = 16

    public var body: some View {
        let shown = ToastStack.shown(toasts)
        VStack(alignment: .trailing, spacing: Tokens.Space.sp8) {
            ForEach(shown) { toast in
                ToastView(toast, onClose: { onClose(toast.id) }, onHover: { onHover(toast.id, $0) })
                    // Entering: it slides in 16 pt from the right and fades in over
                    // `slow_ms`; leaving: it fades in `fast_ms` (1.7 #15).
                    .transition(
                        .asymmetric(
                            insertion: .opacity.combined(with: .offset(x: ToastStack.slide))
                                .animation(look.animation(.slow)),
                            removal: .opacity.animation(look.exitAnimation)))
            }
        }
        // The others reflow on `smooth` when one comes or goes.
        .animation(look.spring(.smooth), value: shown.map(\.id))
        .padding(Tokens.Space.sp16)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
    }
}
