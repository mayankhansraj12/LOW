import Foundation
import LowProtocol

// What the composer's slash commands hand to the app (`ComposerIntent`).

extension AppModel {
    /// `/help`, `/theme` without a name, a note, `/quit` and `/tui` or `/gui`, for a session.
    public func composerIntent(_ intent: ComposerIntent, for id: SessionID) {
        switch intent {
        case .help:
            // The palette's `/` list: every command with what it does.
            openPaletteForComposer()?.query = "/"
        case .pickTheme:
            openPaletteForComposer()?.begin(.theme)
        case .note(let text):
            if !text.isEmpty { toast(text) }
        case .quit:
            // The session's tab closes: nothing is selected, and the session is left.
            if selection == id { Task { await select(nil) } }
        case .switchView:
            guard let model = sessions.model(for: id) else { return }
            setView(model.viewMode == .rich ? .terminal : .rich, for: id)
        case .openUsage(let arg):
            openUsage(arg)
        case .openSettings(let words):
            openSettings(words)
        case .openModels(let view):
            let word = (view ?? "").trimmingCharacters(in: .whitespaces)
            openModels(on: ModelsModel.Tab(rawValue: word) ?? .library)
        case .toggleThinking, .rewind, .chooseModel, .manageModels, .openPlan, .openAgents,
            .allowEverything:
            break
        }
    }

    /// `/settings [words]` and `/config`, from the composer or the terminal view
    /// (plan-tui-settings 2.2): no words, Settings on the section last shown; a section's
    /// name or the start of one (`prov`, `mcp`, `keys`), that section; `skills`, Context,
    /// where the skills are; `models` and `usage`, those screens; a row's id, the row
    /// highlighted; anything else, Settings searching for the words.
    public func openSettings(_ words: String? = nil) {
        let w = (words ?? "").trimmingCharacters(in: .whitespaces).lowercased()
        switch AppModel.settingsPlace(w) {
        case .models:
            openModels(on: .library)
            return
        case .usage:
            openUsage()
            return
        case .section(let section):
            settings.open(section)
        case nil where settings.searchRows.contains(where: { $0.id == w }):
            settings.reveal(w)
        case nil:
            settings.query = w
        }
        guard let open = paletteHandOff else {
            toast(AppModel.settingsInTheApp)
            return
        }
        open(.action("settings." + settings.section.rawValue))
    }

    /// What a window without its palette yet says to `/settings`.
    public static let settingsInTheApp = "Settings are in the app: ⌘, opens them."

    /// Where `/settings`'s words lead: a section, the model manager or Usage; `nil` for a
    /// row's id or words to search for. No words: the section last shown.
    enum SettingsPlace: Equatable {
        case section(SettingsSection)
        case models
        case usage
    }

    static func settingsPlace(_ word: String) -> SettingsPlace? {
        switch word {
        case "": return nil
        case "keys", "shortcuts": return .section(.keybindings)
        case "mcp": return .section(.mcp)
        case "local": return .section(.localModels)
        case "skills": return .section(.context)
        case "models", "manager", "model-manager": return .models
        case "usage": return .usage
        default: break
        }
        let slug = { (s: SettingsSection) in
            s.title.lowercased().replacingOccurrences(of: " ", with: "-")
        }
        return SettingsSection.allCases.first {
            $0.title.lowercased().hasPrefix(word) || slug($0).hasPrefix(word)
        }.map(SettingsPlace.section)
    }

    /// The palette, opened for the composer with the window's way of carrying out choices.
    private func openPaletteForComposer() -> PaletteModel? {
        if palette == nil {
            let handOff = paletteHandOff ?? { _ in }
            openPalette(handOff: handOff)
        }
        return palette
    }
}
