import LowModels
import LowProtocol
import SwiftUI

// What the window does with the palette's choices that `AppModel.perform` leaves to it
// (6.6): the actions of the keyboard map and of 6.6, projects, settings, models and text
// sizes. Most are a menu bar command (`AppMenu`), so the palette and the menus do the same.

/// Where a choice of the palette goes.
public enum PaletteRoute: Hashable, Sendable {
    /// A command of the menu bar.
    case command(AppCommand)
    /// A slash command in the session on screen (Compact, Clear).
    case slash(String)
    /// A new session in this project.
    case newSession(ProjectID)
    /// The session on screen moves to this model.
    case model(ModelRef)
    /// The text size, as a factor of 1.
    case textSize(Double)
    /// The settings window on a section, with a row highlighted when there is one.
    case settings(SettingsSection, row: String?)
    /// A session action of the keyboard map (Ctrl+T, the approval keys, ...).
    case session(SessionRequest)
    case focusComposer
    case copyResumeCommand
    case restartEngine
    /// About, with a check for updates under way.
    case checkForUpdates
    /// Nothing the shell can do yet; the report of package M2 lists these.
    case none

    /// The route of a target.
    public static func of(_ target: PaletteItem.Target) -> PaletteRoute {
        switch target {
        case .action(let id):
            return action(id)
        case .project(let id):
            return .newSession(id)
        case .option(.project, let id):
            // "New session in a chosen project", after its step.
            return .newSession(ProjectID(id))
        case .setting(let setting):
            return PaletteRoute.setting(setting)
        case .option(.model, let value):
            return ModelRef(value).map(PaletteRoute.model) ?? .none
        case .option(.textSize, let value):
            return Double(value).map { .textSize($0 / 100) } ?? .none
        case .session, .command, .option:
            // `AppModel.perform` carries these out.
            return .none
        }
    }

    /// A single setting of the palette: its section, and its row when Settings has one of
    /// that label.
    public static func setting(_ setting: PaletteSetting) -> PaletteRoute {
        guard let section = SettingsSection.allCases.first(where: { $0.title == setting.section })
        else { return .none }
        let row = SettingsCatalog.rows(in: section).first { $0.label == setting.label }
        return .settings(section, row: row?.id)
    }

    /// The actions of the catalog (`PaletteAction.all`), by name.
    public static func action(_ id: String) -> PaletteRoute {
        if id.hasPrefix("settings."),
            let section = SettingsSection(rawValue: String(id.dropFirst("settings.".count)))
        {
            return .settings(section, row: nil)
        }
        if let command = commands[id] { return .command(command) }
        if let request = sessionActions[id] { return .session(request) }
        switch id {
        case "composer.focus": return .focusComposer
        case "session.compact": return .slash("/compact")
        case "session.clear": return .slash("/clear")
        case "session.copy_resume": return .copyResumeCommand
        case "app.restart_engine": return .restartEngine
        case "app.check_updates": return .checkForUpdates
        default: return .none
        }
    }

    /// The actions that are a command of the menu bar.
    static let commands: [String: AppCommand] = [
        "session.new": .newSession, "session.new_in": .newSessionIn,
        "view.terminal": .terminalView, "view.sidebar": .sidebar, "view.inspector": .inspector,
        "inspector.changes": .changes, "view.agents": .agents, "session.prev": .previousSession,
        "session.next": .nextSession, "session.next_attention": .nextWaiting,
        "sidebar.search": .searchSessions, "app.models": .models, "app.usage": .usage,
        "app.settings": .settings,
        "app.shortcuts": .shortcuts, "app.pane_next": .nextPane, "app.pane_prev": .previousPane,
        "app.zoom_in": .zoomIn, "app.zoom_out": .zoomOut, "app.zoom_reset": .zoomReset,
        "app.quit": .quit, "turn.stop": .stop, "mode.cycle": .nextMode,
        "app.density": .compactDensity, "project.add": .addProject,
        "session.rewind": .rewindLastTurn, "session.rename": .rename,
        "session.archive": .archive, "session.fork": .fork,
    ]

    /// The session actions of the keyboard map, which the session on screen carries out.
    static let sessionActions: [String: SessionRequest] = [
        "reasoning.toggle": .toggleReasoning, "tool.toggle_last": .toggleLastTool,
        "transcript.latest": .latest, "transcript.prev_user": .previousUserMessage,
        "transcript.next_user": .nextUserMessage, "reply.copy": .copyReply,
        "approval.allow_once": .allowOnce, "approval.allow_always": .allowAlways,
        "approval.deny": .deny, "composer.attach": .attachFiles, "composer.files": .goToFiles,
        "queued.send_now": .sendQueuedNow,
    ]

    /// Carry out a choice the app model left to the window.
    @MainActor public static func perform(
        _ target: PaletteItem.Target, on model: AppModel, openSettings: @escaping () -> Void,
        quit: @escaping () -> Void
    ) {
        switch of(target) {
        case .command(let command):
            AppMenu.perform(command, on: model, openSettings: openSettings, quit: quit)
        case .slash(let name):
            Task { await model.perform(.command(name)) }
        case .newSession(let project):
            Task { await model.newSession(in: project) }
        case .model(let ref):
            Task { await model.setModel(ref) }
        case .textSize(let factor):
            model.setTextScale(factor)
        case .settings(let section, let row):
            if let row {
                model.settings.reveal(row)
            } else {
                model.settings.open(section)
            }
            openSettings()
        case .session(.attachFiles):
            // The image chooser, for the composer of the session on screen (F5-07).
            if let id = model.selection, let session = model.sessions.model(for: id) {
                AddButton.pickFiles(into: session.composer)
            }
        case .session(let request):
            Task { await model.request(request) }
        case .focusComposer:
            model.window.requestFocus(.composer)
        case .copyResumeCommand:
            if let id = model.selection { model.copyResumeCommand(id) }
        case .restartEngine:
            model.restartEngine()
        case .checkForUpdates:
            model.settings.reveal("about.updates")
            openSettings()
            Task { await model.settings.checkUpdates() }
        case .none:
            break
        }
    }
}
