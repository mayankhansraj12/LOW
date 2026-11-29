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
        case .toggleThinking, .rewind, .chooseModel, .manageModels, .openPlan, .allowEverything:
            break
        }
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
