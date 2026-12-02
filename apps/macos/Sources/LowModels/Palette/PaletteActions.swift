import Foundation

extension PaletteAction {
    /// Every action of the palette (6.6), in the order ties are ranked: the keyboard map of
    /// 7.1 (without the palette itself, the switcher, which needs Ctrl held, and "Session 1
    /// to 9"), then the actions 6.6 adds, then each section of Settings. Titles of the
    /// keyboard map are 7.1's own words, a row naming two actions split in two.
    public static let all: [PaletteAction] = keyboardMap + more + settingsSections

    /// The actions of 7.1, by their names in `[keys]`.
    public static let keyboardMap: [PaletteAction] = [
        // General
        PaletteAction("session.new", "New session", icon: "plus", hasShortcut: true),
        PaletteAction(
            "session.new_in", "New session in a chosen project", icon: "plus", hasShortcut: true,
            step: .project),
        PaletteAction(
            "view.terminal", "Rich or terminal view", icon: "terminal", hasShortcut: true,
            needs: .session),
        PaletteAction(
            "view.sidebar", "Show or hide the sidebar", icon: "sidebar", hasShortcut: true),
        PaletteAction(
            "view.inspector", "Show or hide the inspector", icon: "inspector", hasShortcut: true,
            needs: .session),
        PaletteAction(
            "inspector.changes", "Open the Review tab", icon: "diff", hasShortcut: true,
            needs: .session),
        PaletteAction(
            "view.agents", "Show agents", icon: "agents", hasShortcut: true, needs: .session),
        PaletteAction("session.prev", "Session above", icon: "arrow_up", hasShortcut: true),
        PaletteAction("session.next", "Session below", icon: "arrow_down", hasShortcut: true),
        PaletteAction(
            "session.next_attention", "Next session that needs you", icon: "alert",
            hasShortcut: true, needs: .waiting),
        PaletteAction("sidebar.search", "Search sessions", icon: "search", hasShortcut: true),
        PaletteAction("app.models", "Model manager", icon: "chip", hasShortcut: true),
        PaletteAction("app.usage", "Usage", icon: "usage", hasShortcut: true),
        PaletteAction("app.settings", "Settings", icon: "settings", hasShortcut: true),
        PaletteAction("app.shortcuts", "List of shortcuts", icon: "keyboard", hasShortcut: true),
        PaletteAction("app.pane_next", "Next pane", icon: "chevron_right", hasShortcut: true),
        PaletteAction("app.pane_prev", "Previous pane", icon: "chevron_left", hasShortcut: true),
        PaletteAction("app.zoom_in", "Text size: larger", icon: "eye", hasShortcut: true),
        PaletteAction("app.zoom_out", "Text size: smaller", icon: "eye", hasShortcut: true),
        PaletteAction("app.zoom_reset", "Text size: reset", icon: "eye", hasShortcut: true),
        PaletteAction("app.quit", "Quit", icon: "close", hasShortcut: true),
        PaletteAction(
            "session.fork", "Fork this session", icon: "fork", needs: .session),
        // Session
        PaletteAction(
            "composer.focus", "Go to the composer", icon: "chat", hasShortcut: true,
            needs: .session),
        PaletteAction("turn.stop", "Stop the turn", icon: "stop", hasShortcut: true, needs: .turn),
        PaletteAction(
            "mode.cycle", "Next permission mode", icon: "shield", hasShortcut: true,
            needs: .session),
        PaletteAction(
            "reasoning.toggle", "Show or hide reasoning", icon: "thought", hasShortcut: true,
            needs: .session),
        PaletteAction(
            "tool.toggle_last", "Open or close the last tool", icon: "terminal",
            hasShortcut: true, needs: .session),
        PaletteAction(
            "transcript.latest", "Jump to latest", icon: "arrow_down", hasShortcut: true,
            needs: .session),
        PaletteAction(
            "transcript.prev_user", "Previous message of yours", icon: "arrow_up",
            hasShortcut: true, needs: .session),
        PaletteAction(
            "transcript.next_user", "Next message of yours", icon: "arrow_down",
            hasShortcut: true, needs: .session),
        PaletteAction(
            "reply.copy", "Copy the last reply", icon: "copy", hasShortcut: true, needs: .session),
        PaletteAction(
            "composer.attach", "Attach files", icon: "paperclip", hasShortcut: true,
            needs: .session),
        PaletteAction(
            "composer.files", "Go to the attached files", icon: "paperclip", needs: .session),
        // A message can be waiting only while a turn runs.
        PaletteAction(
            "queued.send_now", "Send the queued message now", icon: "arrow_up", needs: .turn),
        // Approvals
        PaletteAction(
            "approval.allow_once", "Allow once", icon: "check", hasShortcut: true,
            needs: .approval),
        PaletteAction(
            "approval.allow_always", "Always allow", icon: "shield", hasShortcut: true,
            needs: .approval),
        PaletteAction("approval.deny", "Deny", icon: "close", hasShortcut: true, needs: .approval),
    ]

    /// The actions 6.6 lists after the keyboard map ("copy the last reply" is `reply.copy`).
    public static let more: [PaletteAction] = [
        PaletteAction("session.model", "Change model", icon: "chip", needs: .session, step: .model),
        PaletteAction(
            "session.effort", "Set effort", icon: "thought", needs: .session, step: .effort),
        PaletteAction("session.mode", "Set mode", icon: "shield", needs: .session, step: .mode),
        PaletteAction("app.theme", "Switch theme", icon: "contrast", step: .theme),
        PaletteAction("app.density", "Toggle compact density", icon: "contrast"),
        PaletteAction("app.text_size", "Text size", icon: "eye", step: .textSize),
        PaletteAction("project.add", "Add a project…", icon: "folder"),
        PaletteAction(
            "session.compact", "Compact the conversation", icon: "context", command: "/compact",
            needs: .session),
        PaletteAction(
            "session.clear", "Clear the conversation", icon: "trash", command: "/clear",
            needs: .session),
        PaletteAction("session.rewind", "Rewind the last turn…", icon: "undo", needs: .session),
        PaletteAction(
            "session.copy_resume", "Copy the resume command", icon: "copy", needs: .session),
        PaletteAction("session.rename", "Rename the session", icon: "edit", needs: .session),
        PaletteAction("session.archive", "Archive the session", icon: "archive", needs: .session),
        PaletteAction("app.check_updates", "Check for updates", icon: "refresh"),
        PaletteAction("app.restart_engine", "Restart the engine", icon: "refresh"),
    ]

    /// One action per section of Settings (6.4), with the section's icon.
    public static let settingsSections: [PaletteAction] = [
        ("general", "General", "settings"), ("appearance", "Appearance", "contrast"),
        ("providers", "Providers", "key"), ("local_models", "Local models", "chip"),
        ("permissions", "Permissions", "shield"), ("keybindings", "Keybindings", "keyboard"),
        ("context", "Context", "context"), ("projects", "Projects", "folder"),
        ("advanced", "Advanced", "terminal"), ("about", "About", "info"),
    ].map { PaletteAction("settings." + $0.0, "Settings › " + $0.1, icon: $0.2) }
}

extension PaletteSetting {
    /// The single settings of 6.4 that have a row of their own, by section. The egui app's
    /// renderer row is left out: it does not exist on macOS.
    public static let all: [PaletteSetting] =
        [
            "General": [
                "Default view", "When LOW starts", "Send with",
                "Notify when a session finishes / needs approval or asks / fails / a download finishes",
                "Only when LOW is in the background", "Play a sound", "The low command",
                "Check for updates",
            ],
            "Appearance": [
                "Theme", "Follow the system's light or dark setting", "Density", "Text size",
                "Wide transcript", "Show reasoning", "Tool steps", "Wrap code", "Reduce motion",
                "Low-memory mode",
            ],
            "Providers": ["Default model", "Default effort"],
            "Local models": [
                "llama-server program", "Keep models loaded", "Port",
                "Memory kept free for the system", "Models folder", "Hugging Face token",
            ],
            "Permissions": ["Default mode", "Rules", "Folders LOW may also write to"],
            "Context": [
                "Compact automatically", "Warn at", "Compact at, local models",
                "Compact at, cloud models", "Longest tool result, local models",
                "Longest tool result, cloud models", "Largest window for cloud models",
                "Memory files", "Memory budget, local / cloud",
            ],
            "Advanced": [
                "Files", "Engine", "Fall back to another Claude model after a refusal",
                "Diagnostics", "Setup",
            ],
        ].sorted { sectionOrder($0.key) < sectionOrder($1.key) }
        .flatMap { section, labels in labels.map { PaletteSetting(section, $0) } }

    /// The sections in Settings' order (6.4).
    public static let sections = [
        "General", "Appearance", "Providers", "Local models", "Permissions", "Keybindings",
        "Context", "Projects", "Advanced", "About",
    ]

    private static func sectionOrder(_ section: String) -> Int {
        sections.firstIndex(of: section) ?? sections.count
    }
}
