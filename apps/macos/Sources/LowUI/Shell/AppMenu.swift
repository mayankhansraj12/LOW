import LowModels
import LowProtocol
import SwiftUI

// The menu bar (ui-spec 9.2), built from the keyboard map (7.1). Every global key of 7.1
// (G) is a menu item, so it works wherever focus is, the terminal view included: the app's
// menus take a key before any view does. `LowApp/AppCommands.swift` draws this table; the
// tests read it.

/// What a menu item does.
public enum AppCommand: Hashable, Sendable {
    case settings
    case quit
    case newSession
    case newSessionIn
    case addProject
    case sidebar
    case inspector
    case changes
    case richView
    case terminalView
    case zoomIn
    case zoomOut
    case zoomReset
    case compactDensity
    case palette
    case searchSessions
    case models
    case nextPane
    case previousPane
    case stop
    case nextMode
    case chooseModel
    case chooseEffort
    case compact
    case rewindLastTurn
    case rename
    case archive
    case previousSession
    case nextSession
    case nextWaiting
    case recentSession
    /// Session 1 to 9 in the sidebar.
    case session(Int)
    case shortcuts
}

/// One item of the menu bar.
public struct AppMenuItem: Identifiable, Hashable, Sendable {
    public var command: AppCommand
    public var title: String
    /// The action of 7.1 whose chord it carries, as the user bound it.
    public var action: KeyAction?
    /// Its own chord, for keys 7.1 names without an action of their own (⌘1 to ⌘9).
    public var chord: KeyChord?
    /// It shows a check mark when on.
    public var isToggle: Bool

    public var id: String { title }

    public init(
        _ command: AppCommand, _ title: String, action: KeyAction? = nil, chord: KeyChord? = nil,
        isToggle: Bool = false
    ) {
        self.command = command
        self.title = title
        self.action = action
        self.chord = chord
        self.isToggle = isToggle
    }

    /// The chord the item shows and answers to.
    public func shortcut(_ keymap: Keymap) -> KeyChord? {
        action.map { keymap.chord($0) } ?? chord
    }
}

/// The menus of the menu bar that LOW fills (9.2). The LOW menu's About, the Edit menu and
/// the Window menu are the system's.
public enum AppMenuPlace: String, CaseIterable, Hashable, Sendable {
    /// LOW: Settings…, Quit LOW.
    case app = "LOW"
    case file = "File"
    case view = "View"
    case session = "Session"
    case help = "Help"
}

public enum AppMenu {
    /// The menus, each in groups that separators divide.
    public static let menus: [(place: AppMenuPlace, groups: [[AppMenuItem]])] = [
        (
            .app,
            [
                [AppMenuItem(.settings, "Settings…", action: .settings)],
                [AppMenuItem(.quit, "Quit LOW", action: .quit)],
            ]
        ),
        (
            .file,
            [
                [
                    AppMenuItem(.newSession, "New Session", action: .newSession),
                    AppMenuItem(.newSessionIn, "New Session In…", action: .newSessionIn),
                    AppMenuItem(.addProject, "Add Project…"),
                ]
            ]
        ),
        (
            .view,
            [
                [
                    AppMenuItem(.sidebar, "Sidebar", action: .sidebar, isToggle: true),
                    AppMenuItem(.inspector, "Inspector", action: .inspector, isToggle: true),
                    AppMenuItem(.changes, "Changes", action: .changes),
                ],
                [
                    AppMenuItem(.richView, "Rich View", isToggle: true),
                    AppMenuItem(
                        .terminalView, "Terminal View", action: .viewTerminal, isToggle: true),
                ],
                [
                    AppMenuItem(.zoomIn, "Zoom In", action: .zoomIn),
                    AppMenuItem(.zoomOut, "Zoom Out", action: .zoomOut),
                    AppMenuItem(.zoomReset, "Actual Size", action: .zoomReset),
                    AppMenuItem(.compactDensity, "Compact Density", isToggle: true),
                ],
                [
                    AppMenuItem(.palette, "Command Palette", action: .palette),
                    AppMenuItem(.searchSessions, "Search Sessions", action: .searchSessions),
                    AppMenuItem(.models, "Model Manager", action: .models),
                ],
                [
                    AppMenuItem(.nextPane, "Next Pane", action: .nextPane),
                    AppMenuItem(.previousPane, "Previous Pane", action: .previousPane),
                ],
            ]
        ),
        (
            .session,
            [
                [
                    AppMenuItem(.stop, "Stop"),
                    AppMenuItem(.nextMode, "Next Mode"),
                    AppMenuItem(.chooseModel, "Model…"),
                    AppMenuItem(.chooseEffort, "Effort…"),
                    AppMenuItem(.compact, "Compact…"),
                    AppMenuItem(.rewindLastTurn, "Rewind Last Turn…"),
                ],
                [
                    AppMenuItem(.rename, "Rename"),
                    AppMenuItem(.archive, "Archive"),
                ],
                [
                    AppMenuItem(.previousSession, "Previous Session", action: .previousSession),
                    AppMenuItem(.nextSession, "Next Session", action: .nextSession),
                    AppMenuItem(
                        .nextWaiting, "Next Session That Needs You", action: .nextAttention),
                    AppMenuItem(.recentSession, "Recent Session", action: .switcher),
                ],
                (1...9).map { n in
                    AppMenuItem(
                        .session(n), "Session \(n)",
                        chord: KeyChord(.character(Character(String(n))), .command))
                },
            ]
        ),
        (
            .help,
            [[AppMenuItem(.shortcuts, "Keyboard Shortcuts", action: .shortcuts)]]
        ),
    ]

    /// Every item, menu by menu.
    public static var items: [AppMenuItem] {
        menus.flatMap { $0.groups.flatMap { $0 } }
    }

    /// The item of a command.
    public static func item(_ command: AppCommand) -> AppMenuItem? {
        items.first { $0.command == command }
    }

    /// The global actions of 7.1 (marked G), which the menu bar must hold. `session.goto_n`
    /// has no action of its own: it is "Session 1" to "Session 9".
    public static let globalActions: [KeyAction] = [
        .palette, .newSession, .newSessionIn, .viewTerminal, .sidebar, .inspector, .changes,
        .switcher, .previousSession, .nextSession, .nextAttention, .searchSessions, .models,
        .settings, .shortcuts, .nextPane, .previousPane, .zoomIn, .zoomOut, .zoomReset, .quit,
    ]

    /// The second chords of 7.1 for global actions (⇧⌘P, ⌃⇧Tab). A menu item has one key
    /// equivalent, so the app catches these itself.
    public static func alternates(_ keymap: Keymap) -> [(chord: KeyChord, command: AppCommand)] {
        var out: [(KeyChord, AppCommand)] = []
        for item in items {
            guard let action = item.action, keymap.overrides[action.rawValue] == nil,
                let alternate = action.alternateChord, globalActions.contains(action)
            else { continue }
            out.append((alternate, item.command))
        }
        return out
    }

    /// The command a key press runs as a second chord, if any.
    public static func alternate(for chord: KeyChord, keymap: Keymap) -> AppCommand? {
        alternates(keymap).first { $0.chord == chord }?.command
    }

    // MARK: Running

    /// Whether the item can run now.
    @MainActor public static func isEnabled(_ command: AppCommand, _ model: AppModel) -> Bool {
        let session =
            model.route == .workspace
            && model.selection.flatMap {
                model.sessions.model(for: $0)
            } != nil
        let connected = model.host == .connected
        switch command {
        case .newSession, .newSessionIn, .addProject: return connected
        case .changes, .richView, .terminalView, .stop, .nextMode, .chooseModel, .chooseEffort,
            .compact, .rewindLastTurn, .rename, .archive:
            return session
        case .models: return model.route != .onboarding
        default: return true
        }
    }

    /// Whether a toggle item has its check mark.
    @MainActor public static func isOn(_ command: AppCommand, _ model: AppModel) -> Bool {
        let view = model.selection.flatMap { model.sessions.model(for: $0) }?.viewMode
        switch command {
        case .sidebar: return model.window.sidebarOpen
        case .inspector: return model.window.inspectorOpen
        case .richView: return view == .rich
        case .terminalView: return view == .terminal
        case .compactDensity: return model.display.compact
        default: return false
        }
    }

    /// Run a command. `openSettings` and `quit` are the app's.
    @MainActor public static func perform(
        _ command: AppCommand, on model: AppModel, openSettings: () -> Void = {},
        quit: () -> Void = {}
    ) {
        let selected = model.selection
        switch command {
        case .settings, .shortcuts:
            openSettings()
        case .quit:
            quit()
        case .newSession:
            Task { await model.newSession() }
        case .newSessionIn:
            model.newSessionIn()
        case .addProject:
            Task { await model.addProject() }
        case .sidebar:
            model.toggleSidebar()
        case .inspector:
            model.toggleInspector()
        case .changes:
            model.toggleChanges()
        case .richView:
            if let selected { model.setView(.rich, for: selected) }
        case .terminalView:
            model.toggleTerminalView()
        case .zoomIn:
            model.zoom(in: true)
        case .zoomOut:
            model.zoom(in: false)
        case .zoomReset:
            model.zoomReset()
        case .compactDensity:
            model.setCompact(!model.display.compact)
        case .palette:
            model.togglePalette()
        case .searchSessions:
            model.focusSearch()
        case .models:
            model.openModels()
        case .nextPane:
            model.focusPane(forward: true)
        case .previousPane:
            model.focusPane(forward: false)
        case .stop:
            Task { await model.stopTurn() }
        case .nextMode:
            Task { await model.nextMode() }
        case .chooseModel:
            if let selected { model.window.request(.chooseModel, for: selected) }
        case .chooseEffort:
            if let selected { model.window.request(.chooseEffort, for: selected) }
        case .compact:
            if let selected { model.window.request(.compact, for: selected) }
        case .rewindLastTurn:
            if let selected { model.window.request(.rewindLastTurn, for: selected) }
        case .rename:
            if let selected { Task { await model.startRename(selected) } }
        case .archive:
            if let selected { Task { await model.requestArchive(selected) } }
        case .previousSession:
            Task { await model.selectAdjacent(-1) }
        case .nextSession:
            Task { await model.selectAdjacent(1) }
        case .nextWaiting:
            Task { await model.selectNextWaiting() }
        case .recentSession:
            Task { await model.selectPrevious() }
        case .session(let n):
            Task { await model.selectNumber(n) }
        }
    }
}
