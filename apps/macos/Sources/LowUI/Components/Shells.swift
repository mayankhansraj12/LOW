import SwiftUI

/// A tooltip as LOW draws it (ui-spec 5.11): padding 4 x 8, radius `r.sm`, fill
/// `overlay`, a 1 pt `border` and the `overlay` shadow, text in `small`; a keycap may follow
/// at 6. At most 280 wide, then it wraps. On macOS the app shows the system's tooltip with
/// `lowHelp` (9.2); this view is for the gallery and for surfaces LOW draws itself.
public struct TooltipView: View {
    let text: String
    let keycap: KeycapLabel?
    @Environment(\.look) private var look

    public init(_ text: String, keycap: KeycapLabel? = nil) {
        self.text = text
        self.keycap = keycap
    }

    /// Role and name: text. It never contains anything to click.
    public nonisolated static func descriptor(_ text: String) -> A11yDescriptor {
        A11yDescriptor(.text, text)
    }

    public var body: some View {
        CappedWidth(Tokens.Layout.tooltipMaxW) {
            HStack(spacing: Tokens.Space.sp6) {
                Text(text).lowFont(.small).fixedSize(horizontal: false, vertical: true)
                if let keycap {
                    Keycap(keycap)
                }
            }
            .padding(.vertical, Tokens.Space.sp4)
            .padding(.horizontal, Tokens.Space.sp8)
        }
        .foregroundStyle(look.color(.text))
        .floatingSurface(.overlay, corner: Tokens.Radius.sm)
        .accessibility(TooltipView.descriptor(text), grouping: .combine)
    }
}

extension View {
    /// The tooltip of a control: its name and, when it has one, its shortcut, as the
    /// system's tooltip shows it on macOS ("Sidebar (⌘B)", 9.2).
    public func lowHelp(_ name: String, shortcut: KeyAction? = nil) -> some View {
        modifier(LowHelp(name: name, shortcut: shortcut))
    }
}

private struct LowHelp: ViewModifier {
    let name: String
    let shortcut: KeyAction?
    @Environment(\.keymap) private var keymap

    func body(content: Content) -> some View {
        content.help(IconButton.tooltip(name, shortcut: shortcut.map { keymap.chord($0) }))
    }
}

/// The content of a popover (5.11): 320 wide (480 at most), padding 12, fill `overlay`.
/// Inside the system's popover (`lowPopover`) the system draws the edge; on its own, for
/// the gallery, it draws the floating surface: radius `r.lg`, 1 pt `border`, the `overlay`
/// shadow.
public struct PopoverShell<Content: View>: View {
    let content: Content
    @Environment(\.look) private var look
    @Environment(\.inSystemPresentation) private var inSystem

    public init(@ViewBuilder content: () -> Content) {
        self.content = content()
    }

    public var body: some View {
        // 320 wide; wider content may take it to 480.
        let body = CappedWidth(Tokens.Layout.popoverMaxW) {
            content
                .padding(Tokens.Space.sp12)
                .frame(minWidth: Tokens.Layout.popoverW, alignment: .leading)
        }
        .foregroundStyle(look.color(.text))
        if inSystem {
            body.background(look.color(.overlay))
        } else {
            body.floatingSurface(.overlay, corner: Tokens.Radius.lg)
        }
    }
}

/// A dialog (5.11): 440 wide (a dialog with a wide table may ask for more), padding 20;
/// the title in `heading`, the text in `ui` `text_muted`, then the content (no wider than
/// the width inside the padding, `inner`), then the actions at the bottom right, 8 apart,
/// the main action last and each at least 72 wide. Mark the default button with
/// `.keyboardShortcut(.defaultAction)` and Cancel with `.keyboardShortcut(.cancelAction)`:
/// Enter runs the default and Esc cancels. When the main action destroys something it is a
/// solid danger button and Cancel is the default. On macOS a dialog is a sheet
/// (`lowSheet`); on its own, for the gallery, it draws the modal surface.
public struct DialogShell<Content: View, Actions: View>: View {
    let title: String
    let message: String?
    let width: CGFloat
    let content: Content
    let actions: Actions
    @Environment(\.look) private var look
    @Environment(\.inSystemPresentation) private var inSystem

    public init(
        _ title: String, message: String? = nil, width: CGFloat = Tokens.Layout.dialogW,
        @ViewBuilder content: () -> Content, @ViewBuilder actions: () -> Actions
    ) {
        self.title = title
        self.message = message
        self.width = width
        self.content = content()
        self.actions = actions()
    }

    /// The width inside the padding, which the content fills.
    public static func inner(_ width: CGFloat) -> CGFloat {
        max(0, width - 2 * Tokens.Space.sp20)
    }

    /// Role and name (8.3): a dialog named by its title.
    public nonisolated static func descriptor(_ title: String) -> A11yDescriptor {
        A11yDescriptor(.dialog, title)
    }

    public var body: some View {
        let body = VStack(alignment: .leading, spacing: 0) {
            Text(title)
                .lowFont(.heading)
                .foregroundStyle(look.color(.textStrong))
                .accessibilityAddTraits(.isHeader)
            if let message {
                Text(message)
                    .lowFont(.ui)
                    .foregroundStyle(look.color(.textMuted))
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, Tokens.Space.sp6)
            }
            content
                .padding(.top, Tokens.Space.sp16)
            HStack(spacing: Tokens.Space.sp8) {
                Spacer(minLength: 0)
                actions
            }
            .environment(\.inDialogActions, true)
            .padding(.top, Tokens.Space.sp20)
        }
        .padding(Tokens.Space.sp20)
        .frame(width: width, alignment: .leading)
        .foregroundStyle(look.color(.text))
        Group {
            if inSystem {
                body.background(look.color(.overlay))
            } else {
                body.floatingSurface(.modal, corner: Tokens.Radius.xl)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(title))
        .accessibilityAddTraits(.isModal)
    }
}

private struct InSystemPresentationKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// The view is inside a popover or sheet the system draws, which supplies the edge.
    var inSystemPresentation: Bool {
        get { self[InSystemPresentationKey.self] }
        set { self[InSystemPresentationKey.self] = newValue }
    }
}

extension View {
    /// Shows `content` in the system's popover (9.2), in a `PopoverShell`. Focus moves into
    /// it; Esc or a click outside closes it and returns focus to its control.
    public func lowPopover<Content: View>(
        isPresented: Binding<Bool>, arrowEdge: Edge = .bottom,
        @ViewBuilder content: @escaping () -> Content
    ) -> some View {
        modifier(LowPopover(isPresented: isPresented, arrowEdge: arrowEdge, body: content))
    }

    /// Shows a dialog as the system's sheet (9.2), over the window.
    public func lowSheet<Content: View>(
        isPresented: Binding<Bool>, @ViewBuilder content: @escaping () -> Content
    ) -> some View {
        modifier(LowSheet(isPresented: isPresented, body: content))
    }
}

private struct LowPopover<Body: View>: ViewModifier {
    @Binding var isPresented: Bool
    let arrowEdge: Edge
    let body: () -> Body
    @Environment(\.look) private var look

    func body(content: Content) -> some View {
        content.popover(isPresented: $isPresented, arrowEdge: arrowEdge) {
            PopoverShell(content: body)
                .environment(\.inSystemPresentation, true)
                .look(look)
                .presentationBackground(look.color(.overlay))
        }
    }
}

private struct LowSheet<Body: View>: ViewModifier {
    @Binding var isPresented: Bool
    let body: () -> Body
    @Environment(\.look) private var look

    func body(content: Content) -> some View {
        content.sheet(isPresented: $isPresented) {
            body()
                .environment(\.inSystemPresentation, true)
                .look(look)
                .presentationBackground(look.color(.overlay))
        }
    }
}

/// The scrim behind the command palette and dialogs that LOW draws itself (3.3).
public struct Scrim: View {
    @Environment(\.look) private var look

    public init() {}

    public var body: some View {
        Rectangle().fill(look.layer(.scrim)).ignoresSafeArea()
    }
}
