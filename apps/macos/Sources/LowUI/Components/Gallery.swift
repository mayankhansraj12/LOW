import LowProtocol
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
            GallerySegmentedAndTabs()
            GalleryPickers()
            GalleryFields()
            GalleryToggles()
            GalleryChips()
            GalleryStatus()
            GalleryProgress()
            GalleryShells()
            GalleryRows()
            GalleryFiles()
            GalleryDisclosure()
            GalleryNotices()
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
    let alignment: VerticalAlignment
    let content: Content
    @Environment(\.look) private var look

    init(
        _ label: String, alignment: VerticalAlignment = .center,
        @ViewBuilder content: () -> Content
    ) {
        self.label = label
        self.alignment = alignment
        self.content = content()
    }

    var body: some View {
        HStack(alignment: alignment, spacing: Tokens.Space.sp16) {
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
            GalleryRow("Own labels") {
                ForEach(GalleryState.allCases) { state in
                    Button {
                    } label: {
                        HStack(spacing: Tokens.Space.sp6) {
                            Text("+18").foregroundStyle(look.color(.diffAdd))
                            Text("\u{2212}4").foregroundStyle(look.color(.diffDel))
                        }
                        .lowFont(.codeSmall, weight: .medium)
                    }
                    .lowButtonStyle(.ghost)
                    .galleryState(state)
                }
                Button {
                } label: {
                    HStack(spacing: Tokens.Space.sp6) {
                        Keycap("1")
                        Text("cargo test")
                    }
                }
                .lowButtonStyle(.secondary, size: .large)
                Button {
                } label: {
                    HStack(spacing: Tokens.Space.sp6) {
                        Text("Always allow")
                        Text("edit(tests/*)").lowFont(.codeSmall, weight: .medium)
                        LowIcon(.chevronDown, size: .mini)
                    }
                }
                .lowButtonStyle()
            }
        }
    }

    @Environment(\.look) private var look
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
                LowPicker(
                    "", name: A11y.model, icon: .chip, placeholder: "Choose a model", menu: [])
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

private enum ViewChoice: Hashable { case rich, terminal }
private enum ModelsChoice: Hashable { case installed, catalog, downloads, running }
private enum InspectorChoice: Hashable { case changes, plan, context, model }

private struct GallerySegmentedAndTabs: View {
    @State private var view = ViewChoice.rich
    @State private var models = ModelsChoice.installed
    @State private var tab = InspectorChoice.changes

    private var viewSegments: [Segment<ViewChoice>] {
        [
            Segment(.rich, A11y.rich, icon: .chat),
            Segment(.terminal, A11y.terminal, icon: .terminal),
        ]
    }

    private var tabs: [TabItem<InspectorChoice>] {
        [
            TabItem(
                .changes, A11y.review, icon: .diff, badge: "2", badgeValue: "2 files",
                shortcut: .changes),
            TabItem(.plan, A11y.plan, icon: .plan, badge: "3/5", badgeValue: "3 of 5"),
            TabItem(.context, A11y.context, icon: .context),
            TabItem(.model, A11y.model, icon: .chip),
        ]
    }

    var body: some View {
        GallerySection("Segmented control (5.4) and tabs (5.12)") {
            GalleryRow("Segmented") {
                ForEach(GalleryState.allCases) { state in
                    Segmented(A11y.view, selection: $view, segments: viewSegments)
                        .galleryState(state)
                }
            }
            GalleryRow("With counts") {
                Segmented(
                    "Local models view", selection: $models,
                    segments: [
                        Segment(.installed, "Installed", count: 2),
                        Segment(.catalog, "Catalog"),
                        Segment(.downloads, "Downloads", count: 1),
                        Segment(.running, "Running", count: 1, isEnabled: false),
                    ])
            }
            GalleryRow("Tabs") {
                TabBar(A11y.inspector, selection: $tab, tabs: tabs).frame(width: 360)
                TabBar(A11y.inspector, selection: $tab, tabs: tabs)
                    .frame(width: 360)
                    .previewInteraction(.focused)
            }
            GalleryRow("Icons only") {
                TabBar(A11y.inspector, selection: $tab, tabs: tabs, iconsOnly: true)
                    .frame(width: 300)
                TabBar(A11y.inspector, selection: $tab, tabs: tabs)
                    .frame(width: 360)
                    .previewInteraction(.hover)
            }
        }
    }
}

private struct GalleryFields: View {
    @State private var empty = ""
    @State private var filled = "http://127.0.0.1:11434"
    @State private var number = 32768
    @State private var wrong = "12"
    @State private var key = "sk-ant-0123456789"
    @State private var chord: KeyChord? = KeyAction.sidebar.defaultChord
    @State private var notes = "Always run cargo fmt before finishing."

    var body: some View {
        GallerySection("Text field (5.6)") {
            GalleryRow("States") {
                ForEach(GalleryState.allCases) { state in
                    LowField(name: "Server address", text: $filled).galleryState(state)
                        .frame(width: 190)
                }
            }
            GalleryRow("Kinds", alignment: .top) {
                LowField(
                    "Server address", text: $empty, placeholder: "http://127.0.0.1:8080",
                    help: "Where the server listens."
                )
                .frame(width: 240)
                LowField(
                    "Model", text: $filled, error: "Nothing answers at this address"
                )
                .frame(width: 240)
                LowField("Folder", text: $filled, isReadOnly: true).frame(width: 240)
                NumberField(
                    "Context window", value: $number, range: 1024...131_072, unit: "tokens",
                    help: "Used when the server does not report it."
                )
                .frame(width: 240)
            }
            GalleryRow("Search") {
                SearchField(A11y.searchSessions, text: $empty).frame(width: 220)
                SearchField(A11y.searchSessions, text: $filled).frame(width: 220)
                SearchField(A11y.searchSessions, text: $empty)
                    .frame(width: 220)
                    .previewInteraction(.focused)
            }
            GalleryRow("Secret, shortcut", alignment: .top) {
                SecretField(
                    "API key", text: $key, help: "Stored in the system keychain."
                )
                .frame(width: 280)
                ShortcutField("Toggle sidebar", chord: $chord)
                ShortcutField("Toggle sidebar", chord: $chord).previewInteraction(.pressed)
                ShortcutField("Search sessions", chord: $chord, conflict: "Toggle sidebar")
            }
            GalleryRow("Multi-line", alignment: .top) {
                LowField("Note", text: $notes, multiline: true).frame(width: 360)
                LowField(name: "Note", text: $empty, placeholder: "What should LOW do instead?")
                    .frame(width: 360)
            }
        }
    }
}

private struct GalleryToggles: View {
    @State private var on = true
    @State private var off = false
    @State private var mode = "ask"
    @State private var path = "local"

    var body: some View {
        GallerySection("Toggle, checkbox, radio, radio card (5.7)") {
            GalleryRow("Toggle") {
                ForEach(GalleryState.allCases) { state in
                    LowToggle(state.rawValue, isOn: $off).galleryState(state)
                }
                ForEach(GalleryState.allCases) { state in
                    LowToggle(state.rawValue, isOn: $on, labelHidden: true).galleryState(state)
                }
            }
            GalleryRow("Checkbox") {
                ForEach(GalleryState.allCases) { state in
                    Checkbox(state.rawValue, isOn: $off).galleryState(state)
                }
                Checkbox("Checked", isOn: $on)
                Checkbox("Mixed", isOn: $off, isMixed: true)
            }
            GalleryRow("Radio group") {
                RadioGroup(
                    "Mode", selection: $mode,
                    options: [
                        ("plan", "Plan only"), ("ask", "Ask first"), ("edits", "Accept edits"),
                    ])
                RadioGroup(
                    "Mode", selection: $mode,
                    options: [("plan", "Plan only"), ("ask", "Ask first")]
                )
                .previewInteraction(.focused)
                RadioGroup("Mode", selection: $mode, options: [("ask", "Disabled")])
                    .disabled(true)
            }
            GalleryRow("Radio cards") {
                RadioCardGroup(
                    "Where should the model run?", selection: $path,
                    options: [
                        .init(
                            "local", "On this computer", detail: "Private, free, slower",
                            icon: .laptop),
                        .init(
                            "cloud", "Cloud API key", detail: "Claude, OpenAI, OpenRouter, Venice",
                            icon: .cloud),
                        .init(
                            "server", "A server I already run",
                            detail: "Ollama, LM Studio, llama-server", icon: .server),
                    ], layout: .row
                )
                .frame(width: 720)
            }
            GalleryRow("Stacked", alignment: .top) {
                RadioCardGroup(
                    "How much should LOW ask before acting?", selection: $mode,
                    options: [
                        .init(
                            "ask", "Ask first", detail: "Edits and commands ask before they run.",
                            tag: "Recommended"),
                        .init(
                            "edits", "Accept edits",
                            detail: "File edits inside the project run without asking."),
                    ]
                )
                .frame(width: 420)
                RadioCard("Hovered", detail: "A card under the pointer.", isSelected: false) {}
                    .previewInteraction(.hover)
                    .frame(width: 260)
                RadioCard("Disabled", detail: "Cannot be chosen now.", isSelected: false) {}
                    .disabled(true)
                    .frame(width: 260)
            }
        }
    }
}

private struct GalleryStatus: View {
    @Environment(\.look) private var look

    var body: some View {
        GallerySection("Status glyphs and the spinner (5.9)") {
            GalleryRow("Sessions") {
                ForEach(StatusKind.allCases, id: \.self) { kind in
                    HStack(spacing: Tokens.Space.sp4) {
                        StatusGlyph(kind)
                        Text(kind.word).lowFont(.small).foregroundStyle(look.color(kind.lineRole))
                    }
                }
            }
            GalleryRow("Tool results") {
                ForEach(ToolState.allCases, id: \.self) { state in
                    HStack(spacing: Tokens.Space.sp4) {
                        StatusGlyph(tool: state)
                        Text(String(describing: state)).lowFont(.small)
                    }
                }
            }
            GalleryRow("To-dos") {
                ForEach([TodoStatus.pending, .inProgress, .done], id: \.self) { status in
                    HStack(spacing: Tokens.Space.sp8) {
                        StatusGlyph(todo: status)
                        Text(status.rawValue).lowFont(.ui)
                    }
                }
            }
            GalleryRow("Spinner") {
                Spinner(.row)
                Spinner(.statusLine)
                Spinner(.large)
                HStack(spacing: Tokens.Space.sp8) {
                    Spinner(.statusLine, isAnimating: true)
                    Text("Thinking").lowFont(.small)
                    Text("· 0:09").lowFont(.small, tabular: true).foregroundStyle(
                        look.color(.textMuted))
                }
                HStack(spacing: Tokens.Space.sp8) {
                    Spinner(.statusLine, isReading: true)
                    Text("Reading 4.1K of 8.1K tok").lowFont(.small)
                }
            }
        }
    }
}

private struct GalleryProgress: View {
    var body: some View {
        GallerySection("Progress bar and memory-fit bar (5.10)") {
            GalleryRow("Progress") {
                ProgressBar("Downloading", value: 0.4).frame(width: 160)
                ProgressBar("Paused", value: 0.62, state: .paused).frame(width: 160)
                ProgressBar("Failed", value: 0.3, state: .failed).frame(width: 160)
                ProgressBar("Reading", value: 0.5, thin: true).frame(width: 160)
            }
            GalleryRow("Memory", alignment: .top) {
                FitBar(
                    MemoryPlan(weightsMb: 5530, kvCacheMb: 2150, computeMb: 410, budgetMb: 10_854)
                )
                .frame(width: 420)
                VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                    FitBar(
                        MemoryPlan(
                            weightsMb: 1843, kvCacheMb: 1024, computeMb: 307, budgetMb: 10_854),
                        form: .plan)
                    FitBar(
                        MemoryPlan(
                            weightsMb: 8900, kvCacheMb: 2000, computeMb: 570, budgetMb: 10_854))
                }
                .frame(width: 420)
            }
            GalleryRow("Load") {
                LoadSequence(
                    model: "bonsai-2.5-27b", stage: .weights, detail: " · needs 7.9 of 10.6 GB"
                )
                .frame(width: 420)
            }
            GalleryRow("Stat tiles", alignment: .top) {
                StatTile(
                    "Cost", value: "$4.12", note: ["12 sessions", "3 models"], isSelected: true
                ) {}
                .frame(width: 160)
                StatTile("Cache", value: nil, note: ["No cached reads"]).frame(width: 160)
            }
            GalleryRow("Stacked", alignment: .top) {
                StackedBar(
                    [
                        StackedPart("System", value: 4200, shown: "4.2K"),
                        StackedPart("Tools", value: 3100, shown: "3.1K"),
                        StackedPart("Messages", value: 9800, shown: "9.8K", isLive: true),
                    ], total: 65_536
                )
                .frame(width: 300)
                StackedBar(
                    [
                        StackedPart("Input", value: 3, shown: "3"),
                        StackedPart("Output", value: 1, shown: "1"),
                    ],
                    form: .row)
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

/// Attached files (5.26): the composer's tile in each state, and the transcript's card.
private struct GalleryFiles: View {
    var body: some View {
        GallerySection("Attached files (5.26)") {
            GalleryRow("Tile") {
                FileTile(
                    name: "screenshot.png", facts: "1456 × 819 · 412 KB · ≈ 1.6K tok", kind: .image)
                FileTile(name: "report.pdf", facts: "PDF · 12 pages · ≈ 41K tok", kind: .pdf)
                    .galleryState(.hover)
                FileTile(name: "notes.md", facts: "Markdown · 212 lines · ≈ 2.4K tok", kind: .text)
                    .galleryState(.focused)
            }
            GalleryRow("Tile states") {
                FileTile(name: "huge.pdf", facts: "", kind: .pdf, state: .reading(progress: 0.31))
                FileTile(
                    name: "manual.pdf", facts: "PDF · 212 pages · ≈ 310K tok", kind: .pdf,
                    state: .choice, short: "too long for this chat")
                FileTile(
                    name: "quarterly-report-final-v3.png", facts: "1456 × 819", kind: .image,
                    state: .refused, short: "this model does not read images")
            }
            GalleryRow("Card") {
                FileCardView(
                    FileCard(
                        n: 1, handle: "#6.f1", blob: "c3", name: "report.pdf", kind: .pdf,
                        facts: "PDF · 12 pages · as text"))
                FileCardView(
                    FileCard(
                        n: 2, handle: "#6.f2", blob: "d4", name: "brief.docx", kind: .doc,
                        facts: "Word document", state: .removed))
            }
        }
    }
}
