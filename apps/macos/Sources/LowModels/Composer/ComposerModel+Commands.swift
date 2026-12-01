import Foundation
import LowProtocol

// The command the draft starts with (ui-spec 5.17), as the terminal and the egui app check
// it: drawn in `accent` when it is a command and in `warning` when no command has its name.

extension ComposerModel {
    /// What is known of the command the draft starts with; `nil` when it starts with none,
    /// or a question waits for the draft as its answer.
    public var commandValidity: ComposerCommandValidity? {
        guard question == nil else { return nil }
        return ComposerCommands.validity(draft, commands: commands)
    }

    /// Where the draft's command is, as a UTF-16 range, for the text view to colour.
    public var commandRange: NSRange? {
        guard commandValidity != nil, let name = ComposerCommands.commandName(draft) else {
            return nil
        }
        let range = (draft as NSString).range(of: name)
        return range.location == NSNotFound ? nil : range
    }
}

extension ComposerModel {
    /// The status line while the draft's command is unknown: the hint, and after Enter on
    /// it how to send it as text.
    public var commandHint: String? {
        guard commandValidity == .unknown, let name = ComposerCommands.commandName(draft) else {
            return nil
        }
        return triedCommand == draft
            ? ComposerCommands.unknownNote(name) : ComposerCommands.unknownHint(name)
    }

    /// Enter in the popup on a command typed in full: it runs rather than being put in.
    func runsChosenCommand(_ popup: ComposerCompletion) -> Bool {
        guard popup.trigger.start == 0, case .command(let c)? = popup.current?.content else {
            return false
        }
        return ComposerCommands.runsOnEnter(typed: ComposerCommands.firstWord(draft), name: c.name)
    }

    /// Tab on a command no one has: the popup lists every command, the choice to take the
    /// first word's place.
    func showAllCommands() {
        showAllFor = ComposerCommands.firstWord(draft)
        refreshCompletion()
    }

    /// The popup of every command, while Tab asked for it and the first word is the same.
    /// Returns whether it is shown.
    func refreshAllCommands() -> Bool {
        let word = ComposerCommands.firstWord(draft)
        guard let all = showAllFor, all == word, controls.enabled, !word.isEmpty else {
            showAllFor = nil
            return false
        }
        let start = (draft as NSString).range(of: word).location
        guard start == 0 else {
            showAllFor = nil
            return false
        }
        let items = commands.filter { $0.name.hasPrefix("/") }
            .map { ComposerCompletionItem(.command($0)) }
        let trigger = ComposerTrigger(
            kind: .commands, start: 0, end: word.utf16.count, query: "")
        let selected = completion?.trigger == trigger ? completion?.selected ?? 0 : 0
        completion = ComposerCompletion(trigger: trigger, items: items, selected: selected)
        return true
    }
}

extension ComposerModel {
    /// The app's page a command asked for, from this composer (`session.send`'s answer) or
    /// from the terminal program (`term.input`'s): `/settings` and `/config` open Settings,
    /// `/models` the model manager, `/usage` the Usage screen, `/skills` Settings where the
    /// skills are.
    public func openLink(_ link: SendResult) {
        switch link.action {
        case .settings: onIntent?(.openSettings(link.arg))
        case .models: onIntent?(.openModels(link.arg))
        case .usage: onIntent?(.openUsage(link.arg))
        case .skills: onIntent?(.openSettings("skills"))
        default: break
        }
    }
}
