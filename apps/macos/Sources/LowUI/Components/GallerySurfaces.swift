import SwiftUI

// The gallery's sections for floating surfaces, rows, disclosures, cards and notices.

struct GalleryShells: View {
    @State private var name = "notes-site"

    var body: some View {
        GallerySection("Tooltip, popover, dialog (5.11)") {
            GalleryRow("Tooltip", alignment: .top) {
                TooltipView("Sidebar", keycap: .action(.sidebar))
                TooltipView("Send when this turn ends")
                TooltipView(
                    "Stop the turn first. A long tooltip wraps once it reaches 280 points of width."
                )
            }
            GalleryRow("Popover", alignment: .top) {
                PopoverShell {
                    VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
                        Text(
                            "Compact the conversation? LOW writes a summary and carries on from it."
                        )
                        .lowFont(.ui)
                        .fixedSize(horizontal: false, vertical: true)
                        HStack(spacing: Tokens.Space.sp8) {
                            Spacer(minLength: 0)
                            LowButton("Cancel", size: .small) {}
                            LowButton("Compact", variant: .primary, size: .small) {}
                        }
                    }
                }
            }
            GalleryRow("Dialog", alignment: .top) {
                DialogShell(
                    "Remove notes-site from LOW?",
                    message: "Its sessions stay on disk. The folder is not touched."
                ) {
                    LowField("Project", text: $name, isReadOnly: true)
                } actions: {
                    LowButton("Cancel") {}
                    LowButton("Remove", variant: .dangerSolid) {}
                }
            }
        }
    }
}

struct GalleryRows: View {
    @State private var open = true
    @State private var closed = false
    @State private var lowMemory = true
    @Environment(\.look) private var look

    private let menu: [MenuEntry] = [
        .item(MenuItem("Open") {}), .item(MenuItem("Rename") {}), .separator,
        .item(MenuItem("Delete…", isDestructive: true) {}),
    ]

    var body: some View {
        GallerySection("Rows (5.13)") {
            GalleryRow("Sessions", alignment: .top) {
                VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                    ProjectListRow(name: "api-server", isOpen: $open, sessions: 4) {}
                    row(
                        "Fix flaky parser test", .needsApproval,
                        "Needs approval · edit tests/parser.rs", "now", selected: true)
                    row("Add retry to the fetch client", .queued, "Queued for bonsai-2.5-27b", "2m")
                    row(
                        "Upgrade dependencies", .finished, "Finished · 6 files changed", "18m",
                        unread: true)
                    row("Document the config options", .running, "Writing · claude-opus-5-5", "5m")
                    ShowMoreRow(count: 7) {}
                }
                .frame(width: 248)
                VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                    ProjectListRow(name: "notes-site", isOpen: $closed, sessions: 3, needYou: 2) {}
                    ProjectListRow(name: "dotfiles", isOpen: $closed, sessions: 5) {}
                    ProjectListRow(name: "old-site", isOpen: $closed, sessions: 1, isMissing: true)
                    {}
                    ProjectListRow(name: "hovered", isOpen: $open, sessions: 1, menu: menu) {}
                        .previewInteraction(.hover)
                    row(
                        "Draft the 0.4 changelog", .failed, "Failed · model ran out of memory", "1d"
                    )
                    row("Explain the build", .idle, "bonsai-2.5-27b · 4 turns", "3d")
                    row("Starting", .starting, "Starting bonsai-2.5-27b", "now")
                    row("Asked", .asked, "Asked a question", "2h")
                    row("Hovered", .idle, "bonsai-2.5-27b · 1 turn", "12 Nov")
                        .previewInteraction(.hover)
                    row("Disconnected", .disconnected, "Disconnected", "2h")
                }
                .frame(width: 248)
                VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                    NavRow(A11y.localModels, icon: .chip) {}
                    NavRow(
                        A11y.settings, icon: .settings, isSelected: true,
                        trailing: .keycap(.settings)
                    ) {}
                    NavRow("Downloads", icon: .download, trailing: .badge("2", .accent)) {}
                    NavRow("Hovered", icon: .key) {}.previewInteraction(.hover)
                    NavRow("Focused", icon: .folder) {}.previewInteraction(.focused)
                }
                .frame(width: 220)
            }
            GalleryRow("Files", alignment: .top) {
                VStack(alignment: .leading, spacing: 0) {
                    FileRow(
                        path: "src/lexer.rs", change: .changed, added: 18, removed: 4,
                        isSelected: true, onRevert: {}, action: {})
                    FileRow(
                        path: "tests/lexer_peek.rs", change: .created, added: 24, removed: 0,
                        isReviewed: true, onRevert: {}, action: {})
                    FileRow(
                        path: "crates/low-view/src/app/a/very/deep/folder/reduce.rs",
                        change: .changed, added: 2, removed: 31, onRevert: {}, action: {}
                    )
                    .previewInteraction(.hover)
                }
                .frame(width: 340)
            }
            GalleryRow("Settings rows", alignment: .top) {
                Card {
                    SettingsToggleRow(
                        "Low-memory mode",
                        detail: "Fewer cells in memory, no shadows, no syntax colours.",
                        isOn: $lowMemory)
                    CardDivider()
                    SettingsRow("Default model", detail: "Used for new sessions.") {
                        LowPicker(
                            "anthropic/claude", name: "Default model", kind: .outlined, menu: [])
                    }
                }
                .frame(width: 600)
            }
            GalleryRow("List rows", alignment: .top) {
                Card {
                    ListRow(isSelected: true, action: {}) {
                        Radio(isOn: true)
                        Text("Anthropic").lowFont(.uiMedium)
                        Text("Claude models").lowFont(.ui).foregroundStyle(look.color(.textMuted))
                    }
                    CardDivider()
                    ListRow(action: {}) {
                        Radio(isOn: false)
                        Text("OpenAI").lowFont(.uiMedium)
                    }
                    .previewInteraction(.hover)
                    CardDivider()
                    ListRow {
                        LowIcon(.chip)
                        Text("This computer: 16 GB memory, Apple M5").lowFont(.ui)
                    }
                }
                .frame(width: 480)
            }
        }
    }

    private func row(
        _ title: String, _ state: StatusKind, _ line2: String, _ time: String,
        selected: Bool = false, unread: Bool = false
    ) -> some View {
        SessionListRow(
            title: title, state: state, line2: line2, time: time, project: "api-server",
            isSelected: selected, isUnread: unread, menu: menu
        ) {}
    }
}

struct GalleryDisclosure: View {
    @State private var open = true
    @State private var closed = false

    var body: some View {
        GallerySection("Disclosure (5.14) and card") {
            GalleryRow("Disclosure", alignment: .top) {
                Disclosure(isExpanded: $open, name: A11y.reasoning, value: "96 words") {
                    Text("Thought · 96 words").lowFont(.ui)
                } content: {
                    Text("The flaky test reads the clock; pin it to a fixed time.")
                        .lowFont(.ui)
                        .italic()
                        .padding(.leading, Tokens.Space.sp20)
                }
                .frame(width: 360)
                Disclosure(
                    isExpanded: $closed, name: "Server log", chevron: .trailing
                ) {
                    Text("Server log").lowFont(.ui)
                } content: {
                    EmptyView()
                }
                .frame(width: 360)
            }
            GalleryRow("Card", alignment: .top) {
                Card(padded: true) {
                    Text("This session").lowFont(.uiStrong)
                    Text("12 turns · 41 requests · 182K tokens read").lowFont(.small)
                }
                .frame(width: 360)
            }
        }
    }
}

struct GalleryNotices: View {
    var body: some View {
        GallerySection("Toast and banner (5.15), skeleton and empty state (5.16)") {
            GalleryRow("Toasts", alignment: .top) {
                VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                    ToastView(
                        ToastContent(
                            id: 1, title: "Added api-server",
                            message: "Its sessions appear in the sidebar.", kind: .success,
                            actionLabel: "New session", action: {}),
                        onClose: {})
                    ToastView(
                        ToastContent(
                            id: 2, title: "Low-memory mode is on",
                            message:
                                "Low-memory mode is on to leave room for the model. Change it in Settings."
                        ),
                        onClose: {})
                }
                VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                    ToastView(
                        ToastContent(
                            id: 3, title: "10 files were left out",
                            message: "Ten files at most are mentioned per drop.", kind: .warning),
                        onClose: {})
                    ToastView(
                        ToastContent(
                            id: 4, title: "The download failed",
                            message: "granite-4.2-8b: the connection was lost.", kind: .error,
                            actionLabel: "Try again", action: {}),
                        onClose: {})
                }
            }
            GalleryRow("Banners", alignment: .top) {
                VStack(spacing: 0) {
                    Banner("No model is set up.", actions: [BannerAction("Set up a model") {}])
                    Banner(
                        "No connection. Models cannot be downloaded now.", kind: .warning,
                        onClose: {})
                    Banner(
                        "The engine stopped. Sessions are saved; restart it to go on.",
                        kind: .error,
                        actions: [BannerAction("Restart") {}, BannerAction("Copy details") {}])
                }
                .frame(width: 720)
            }
            GalleryRow("Skeleton", alignment: .top) {
                Skeleton(lines: 3, delayed: false).frame(width: 300)
                Skeleton(lines: 2, delayed: false).look(lowMemoryLook).frame(width: 160)
            }
            GalleryRow("Empty state", alignment: .top) {
                EmptyState(
                    "No changes yet", message: "Files this session edits appear here.", icon: .diff
                )
                .frame(width: 360, height: 140)
                EmptyState(
                    "No projects yet",
                    message: "Add a folder to start a session in it.", icon: .folder,
                    primary: EmptyStateAction("Add a project") {},
                    secondary: EmptyStateAction("Run setup again") {}
                )
                .frame(width: 400, height: 180)
            }
        }
    }

    @Environment(\.look) private var look

    private var lowMemoryLook: Look {
        var l = look
        l.lowMemory = true
        return l
    }
}
