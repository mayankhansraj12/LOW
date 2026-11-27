import SwiftUI

/// Every component of ui-spec section 5 in every state, drawn with the look in the
/// environment. The screen packages copy from it; tests render it in the four palettes and
/// both densities. Hover, pressed and focused are forced with `previewInteraction`.
public struct ComponentGallery: View {
    @Environment(\.look) private var look

    /// The gallery's width: the width of the mockups' windows.
    public static let width: CGFloat = 1440

    public init() {}

    public var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp32) {
            GalleryHeader()
            GalleryButtons()
            GalleryIconButtons()
            GalleryPickers()
            GalleryChips()
        }
        .padding(Tokens.Space.sp32)
        .frame(width: ComponentGallery.width, alignment: .leading)
        .background(look.color(.background))
        .foregroundStyle(look.color(.text))
    }
}

/// The states a row of the gallery shows a component in.
enum GalleryState: String, CaseIterable, Identifiable {
    case normal = "Default"
    case hover = "Hover"
    case pressed = "Pressed"
    case focused = "Focused"
    case disabled = "Disabled"

    var id: String { rawValue }

    var interaction: Interaction {
        switch self {
        case .normal, .disabled: []
        case .hover: .hover
        case .pressed: [.hover, .pressed]
        case .focused: .focused
        }
    }
}

extension View {
    /// Draws this view in a gallery state.
    func galleryState(_ state: GalleryState) -> some View {
        previewInteraction(state.interaction).disabled(state == .disabled)
    }
}

/// A titled block of the gallery.
struct GallerySection<Content: View>: View {
    let title: String
    let content: Content
    @Environment(\.look) private var look

    init(_ title: String, @ViewBuilder content: () -> Content) {
        self.title = title
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
            Text(title).lowFont(.heading).foregroundStyle(look.color(.textStrong))
            content
        }
    }
}

/// A labelled line of the gallery.
struct GalleryRow<Content: View>: View {
    let label: String
    let content: Content
    @Environment(\.look) private var look

    init(_ label: String, @ViewBuilder content: () -> Content) {
        self.label = label
        self.content = content()
    }

    var body: some View {
        HStack(alignment: .center, spacing: Tokens.Space.sp16) {
            Text(label)
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
                .frame(width: 120, alignment: .leading)
            content
        }
    }
}

private struct GalleryHeader: View {
    @Environment(\.look) private var look

    var body: some View {
        let theme =
            Palette.builtinNames.first { Palette.builtin[$0] == look.palette } ?? "custom"
        HStack(spacing: Tokens.Space.sp8) {
            LowIcon(.logo).foregroundStyle(look.color(.accent))
            Text("LOW components").lowFont(.title).foregroundStyle(look.color(.textStrong))
            Text("\(theme) · \(look.density.rawValue) · \(Int(look.textScale * 100)) %")
                .lowFont(.ui)
                .foregroundStyle(look.color(.textMuted))
        }
    }
}

private struct GalleryButtons: View {
    var body: some View {
        GallerySection("Button (5.2)") {
            ForEach(ButtonVariant.allCases, id: \.self) { variant in
                GalleryRow(String(describing: variant)) {
                    ForEach(GalleryState.allCases) { state in
                        LowButton(state.rawValue, variant: variant) {}
                            .galleryState(state)
                    }
                    LowButton("Loading", variant: variant, isLoading: true) {}
                }
            }
            GalleryRow("Sizes") {
                LowButton("Small", size: .small) {}
                LowButton("Medium") {}
                LowButton("Large", variant: .primary, size: .large) {}
                LowButton("New session", icon: .plus, keycap: .newSession) {}
                LowButton("Allow once", variant: .primary, keycap: .allowOnce) {}
                LowButton("Stop turn", variant: .danger, keycap: .stopTurn) {}
                LowButton("Always allow", menu: [])
                LowButton("Download", variant: .primary, icon: .download, isLoading: true) {}
            }
            GalleryRow("Dialog actions") {
                HStack(spacing: Tokens.Space.sp8) {
                    LowButton("Cancel") {}
                    LowButton("Revert", variant: .dangerSolid) {}
                }
                .environment(\.inDialogActions, true)
            }
        }
    }
}

private struct GalleryIconButtons: View {
    @State private var on = true

    var body: some View {
        GallerySection("Icon button (5.3)") {
            GalleryRow("Regular") {
                ForEach(GalleryState.allCases) { state in
                    IconButton(.sidebar, name: A11y.sidebar, shortcut: .sidebar) {}
                        .galleryState(state)
                }
                IconButton(.inspector, name: A11y.inspector, isOn: $on, shortcut: .inspector)
                IconButton(.more, name: A11y.moreActions, menu: [])
            }
            GalleryRow("Small") {
                ForEach(GalleryState.allCases) { state in
                    IconButton(.copy, name: "Copy message", size: .small) {}
                        .galleryState(state)
                }
                IconButton(.undo, name: "Rewind to here", isOn: $on, size: .small)
            }
            GalleryRow("Every icon") {
                LazyVGrid(
                    columns: Array(repeating: GridItem(.fixed(28), spacing: 4), count: 27),
                    spacing: 4
                ) {
                    ForEach(Icon.allCases, id: \.self) { icon in
                        IconButton(icon, name: icon.rawValue) {}
                    }
                }
                .frame(width: 27 * 32)
            }
            GalleryRow("Every glyph") {
                ForEach(Glyph.allCases, id: \.self) { glyph in
                    LowGlyph(glyph).frame(width: 16)
                }
            }
        }
    }
}

private struct GalleryPickers: View {
    var body: some View {
        GallerySection("Picker and menu (5.5)") {
            GalleryRow("Inline") {
                ForEach(GalleryState.allCases) { state in
                    LowPicker("Ask", name: A11y.permissionMode, icon: .shield, menu: [])
                        .galleryState(state)
                }
                LowPicker("Plan", name: A11y.permissionMode, icon: .shield, tone: .accent, menu: [])
                LowPicker(
                    "Accept edits", name: A11y.permissionMode, icon: .shield, tone: .warning,
                    menu: [])
                LowPicker("Auto", name: A11y.permissionMode, icon: .shield, tone: .error, menu: [])
            }
            GalleryRow("Inline, cut") {
                LowPicker(
                    "bonsai-2.5-27b-instruct-q4_k_m-with-a-very-long-name", name: A11y.model,
                    icon: .chip, menu: [])
                LowPicker("Effort: medium", name: A11y.reasoningEffort, menu: [])
            }
            GalleryRow("Outlined") {
                ForEach(GalleryState.allCases) { state in
                    LowPicker("anthropic/claude", name: A11y.model, kind: .outlined, menu: [])
                        .galleryState(state)
                }
            }
            GalleryRow("Menu") {
                HStack(alignment: .top, spacing: Tokens.Space.sp24) {
                    MenuPanel(GalleryMenus.mode, highlighted: "Ask")
                    MenuPanel(GalleryMenus.model)
                    MenuPanel(GalleryMenus.more, highlighted: "Rename")
                }
            }
        }
    }
}

/// Menus with every kind of line, for the gallery.
@MainActor
enum GalleryMenus {
    static let mode: [MenuEntry] = [
        .item(MenuItem("Plan", detail: "Read-only. LOW proposes, you decide.") {}),
        .item(MenuItem("Ask", detail: "Edits and commands ask first.", isCurrent: true) {}),
        .item(MenuItem("Accept edits", detail: "Edits inside the project run.") {}),
        .note("Shift+Tab cycles"),
    ]

    static let model: [MenuEntry] = [
        .head("On this computer"),
        .item(MenuItem("bonsai-2.5-27b", isCurrent: true, trailing: .value("Ready")) {}),
        .item(MenuItem("granite-4.2-8b", trailing: .value("Stopped")) {}),
        .head("Cloud"),
        .item(MenuItem("claude-sonnet", isEnabled: false, reason: "No key") {}),
        .separator,
        .item(MenuItem("Manage models", trailing: .keycap(.models)) {}),
    ]

    static let more: [MenuEntry] = [
        .item(MenuItem("Rename", icon: .edit) {}),
        .item(MenuItem("Copy resume command", icon: .copy) {}),
        .item(MenuItem("Archive", icon: .archive) {}),
        .separator,
        .item(MenuItem("Delete…", icon: .trash, isDestructive: true) {}),
    ]
}

private struct GalleryChips: View {
    var body: some View {
        GallerySection("Chip, badge, keycap (5.8)") {
            GalleryRow("Chips") {
                Chip("Environment", variant: .quiet)
                Chip("Plain fact")
                Chip.fit(.fits)
                Chip.fit(.tight)
                Chip.fit(.tooBig)
                Chip.fit(.checking)
                Chip.fit(.unknown)
                Chip("Recommended", variant: .accent)
                Chip("Running", variant: .accent, mark: .glyph(.ringDot))
            }
            GalleryRow("Clickable") {
                ForEach(GalleryState.allCases) { state in
                    Chip.file("src/lexer.rs:40-52") {}.galleryState(state)
                }
                Chip.preset("Ollama 127.0.0.1:11434", isSelected: true) {}
                Chip.preset("Custom", isSelected: false) {}
            }
            GalleryRow("Badges") {
                Badge(count: 3)
                Badge(count: 140)
                Badge("3/5", variant: .accent)
                Badge("2 more waiting", variant: .warning)
            }
            GalleryRow("Keycaps") {
                Keycap(.palette)
                Keycap(.allowOnce)
                Keycap(.stopTurn)
                Keycap("1")
                Keycap(.chord(KeyChord(.character("p"), [.shift, .command])))
            }
        }
    }
}

/// The gallery in the four palettes and both densities.
struct ComponentGalleryPreviews: PreviewProvider {
    static var previews: some View {
        ForEach(Palette.builtinNames, id: \.self) { name in
            ForEach(Density.allCases, id: \.self) { density in
                ScrollView {
                    ComponentGallery()
                }
                .look(Look(theme: name, density: density) ?? Look())
                .previewDisplayName("\(name), \(density.rawValue)")
            }
        }
    }
}
