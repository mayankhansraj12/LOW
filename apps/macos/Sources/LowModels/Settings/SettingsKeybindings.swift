import Foundation
import LowProtocol
import Observation

/// The groups of the keyboard map (ui-spec 7.1), in its order.
public enum SettingsShortcutGroup: String, CaseIterable, Identifiable, Hashable, Sendable {
    case general = "General"
    case session = "Session"
    case composer = "Composer"
    case approvals = "Approvals"

    public var id: String { rawValue }

    /// The keys of the group that have no action name, as 7.1 states them.
    public var note: String? {
        switch self {
        case .composer:
            "Enter sends; Shift+Enter, Alt+Enter or Ctrl+J adds a line; Up in an empty box "
                + "recalls; Tab accepts a completion."
        default: nil
        }
    }
}

/// An action of the keyboard map, by the name `[keys]` files it under, with its macOS
/// chords in the one spelling (`SettingsChord`), the first one the one Settings changes.
public struct SettingsShortcut: Identifiable, Hashable, Sendable {
    public var action: String
    public var title: String
    public var group: SettingsShortcutGroup
    public var defaults: [String]
    /// A family of chords (⌘1 … ⌘9) shown as it is, without a capture field.
    public var isFamily: Bool

    public var id: String { action }

    public init(
        _ action: String, _ title: String, _ group: SettingsShortcutGroup, _ defaults: [String],
        isFamily: Bool = false
    ) {
        self.action = action
        self.title = title
        self.group = group
        self.defaults = defaults
        self.isFamily = isFamily
    }

    /// The actions of 7.1 that have a name, with their macOS defaults.
    public static let all: [SettingsShortcut] = [
        // General
        SettingsShortcut("app.palette", "Command palette", .general, ["cmd+k", "cmd+shift+p"]),
        SettingsShortcut("session.new", "New session", .general, ["cmd+n"]),
        SettingsShortcut(
            "session.new_in", "New session in a chosen project", .general, ["cmd+shift+n"]),
        SettingsShortcut("view.terminal", "Rich or terminal view", .general, ["f2"]),
        SettingsShortcut("view.sidebar", "Show or hide the sidebar", .general, ["cmd+b"]),
        SettingsShortcut("view.inspector", "Show or hide the inspector", .general, ["cmd+alt+b"]),
        SettingsShortcut("inspector.changes", "Open the Review tab", .general, ["cmd+shift+d"]),
        SettingsShortcut("view.agents", "Show agents", .general, ["cmd+shift+g"]),
        SettingsShortcut(
            "session.switcher", "Most recent sessions", .general, ["ctrl+tab", "ctrl+shift+tab"]),
        SettingsShortcut(
            "session.goto_n", "Session 1 to 9 in the sidebar", .general,
            (1...9).map { "cmd+\($0)" }, isFamily: true),
        SettingsShortcut("session.prev", "Session above", .general, ["cmd+shift+["]),
        SettingsShortcut("session.next", "Session below", .general, ["cmd+shift+]"]),
        SettingsShortcut(
            "session.next_attention", "Next session that needs you", .general, ["cmd+shift+a"]),
        SettingsShortcut("sidebar.search", "Search sessions", .general, ["cmd+shift+f"]),
        SettingsShortcut("app.models", "Model manager", .general, ["cmd+shift+m"]),
        SettingsShortcut("app.usage", "Usage", .general, ["cmd+shift+u"]),
        SettingsShortcut("app.settings", "Settings", .general, ["cmd+,"]),
        SettingsShortcut("app.shortcuts", "List of shortcuts", .general, ["cmd+/"]),
        SettingsShortcut("app.pane_next", "Next pane", .general, ["f6"]),
        SettingsShortcut("app.pane_prev", "Previous pane", .general, ["shift+f6"]),
        SettingsShortcut("app.zoom_in", "Text size: larger", .general, ["cmd+="]),
        SettingsShortcut("app.zoom_out", "Text size: smaller", .general, ["cmd+-"]),
        SettingsShortcut("app.zoom_reset", "Text size: reset", .general, ["cmd+0"]),
        SettingsShortcut("app.quit", "Quit", .general, ["cmd+q"]),
        SettingsShortcut("session.fork", "Fork this session", .general, []),
        // Session
        SettingsShortcut("composer.focus", "Go to the composer", .session, ["cmd+l"]),
        SettingsShortcut("turn.stop", "Stop the turn", .session, ["esc"]),
        SettingsShortcut("mode.cycle", "Next permission mode", .session, ["shift+tab"]),
        SettingsShortcut("reasoning.toggle", "Show or hide reasoning", .session, ["ctrl+t"]),
        SettingsShortcut("tool.toggle_last", "Open or close the last tool", .session, ["ctrl+o"]),
        SettingsShortcut("transcript.latest", "Jump to latest", .session, ["end", "cmd+down"]),
        SettingsShortcut(
            "transcript.prev_user", "Previous message of yours", .session, ["alt+up"]),
        SettingsShortcut("transcript.next_user", "Next message of yours", .session, ["alt+down"]),
        SettingsShortcut("reply.copy", "Copy the last reply", .session, ["cmd+shift+c"]),
        SettingsShortcut("composer.attach", "Attach files", .session, ["cmd+shift+i"]),
        SettingsShortcut("composer.files", "Go to the attached files", .session, []),
        SettingsShortcut(
            "queued.send_now", "Send the queued message now", .session, []),
        // Approvals
        SettingsShortcut("approval.allow_once", "Allow once", .approvals, ["cmd+enter"]),
        SettingsShortcut("approval.allow_always", "Always allow", .approvals, ["cmd+shift+enter"]),
        SettingsShortcut("approval.deny", "Deny", .approvals, ["cmd+shift+backspace"]),
    ]
}

/// Chords in the one spelling `[keys]`, `keymap.set` and `KeyBinding.chord` use: the
/// modifiers `cmd`, `ctrl`, `alt`, `shift` in that order, then the key (`page_up`, `f1` to
/// `f35`). Other spellings and orders are read and printed in it; the vectors of
/// `tests/fixtures/ui/chords.json` are shared with the Rust keymap.
public enum SettingsChord {
    private static let modifierOrder = ["cmd", "ctrl", "alt", "shift"]

    /// The one spelling of a chord, or nil when a part is not a modifier or key.
    public static func normalize(_ chord: String) -> String? {
        let text = chord.trimmingCharacters(in: .whitespaces).lowercased()
        guard !text.isEmpty else { return nil }
        var parts = text.split(separator: "+", omittingEmptySubsequences: false)
            .map { $0.trimmingCharacters(in: .whitespaces) }
        // "cmd++" and "+": the last key is the plus key.
        if parts.count >= 2, parts.suffix(2) == ["", ""] {
            parts.removeLast(2)
            parts.append("+")
        }
        guard let last = parts.popLast(), let key = key(last) else { return nil }
        var modifiers: Set<String> = []
        for part in parts where !part.isEmpty {
            switch part {
            case "cmd", "command": modifiers.insert("cmd")
            case "ctrl", "control": modifiers.insert("ctrl")
            case "alt", "opt", "option": modifiers.insert("alt")
            case "shift": modifiers.insert("shift")
            default: return nil
            }
        }
        return (modifierOrder.filter(modifiers.contains) + [key]).joined(separator: "+")
    }

    private static func key(_ name: String) -> String? {
        switch name {
        case "enter", "return": "enter"
        case "esc", "escape": "esc"
        case "tab", "space", "backspace", "up", "down", "left", "right", "home", "end": name
        case "delete", "del": "delete"
        case "pageup", "page_up", "pgup": "page_up"
        case "pagedown", "page_down", "pgdn": "page_down"
        case "minus": "-"
        case "plus": "+"
        case "comma": ","
        case "period": "."
        case "slash": "/"
        case "equal", "equals": "="
        default:
            if name.count == 1, let c = name.first, !c.isWhitespace {
                name
            } else if name.hasPrefix("f"), let n = Int(name.dropFirst()), (1...35).contains(n) {
                name
            } else {
                nil
            }
        }
    }
}

/// The chords of an action: the one a capture field changes, and the others it keeps.
public struct SettingsChords: Hashable, Sendable {
    /// The chord the capture field shows; nil when it was cleared.
    public var primary: String?
    public var others: [String]

    public init(primary: String?, others: [String] = []) {
        self.primary = primary
        self.others = others
    }

    /// Every chord, the primary first.
    public var all: [String] { (primary.map { [$0] } ?? []) + others }
}

/// A chord taken while capturing that another action already uses: the field shows it in
/// the error state, "Used by {title}", with "Replace".
public struct SettingsShortcutConflict: Hashable, Sendable {
    public var action: String
    public var chord: String
    /// The action that uses it.
    public var usedBy: SettingsShortcut
}

/// Settings › Keybindings (6.4): the shortcuts of 7.1, each changed by pressing the new
/// chord. A chord in use is a conflict until it is replaced.
///
/// Each change goes to `[keys]` in config.toml through `write` (`keymap.set`), which every
/// frontend reads; `load` takes the table as `settings.get` gives it.
@MainActor @Observable public final class SettingsKeybindings {
    public let shortcuts: [SettingsShortcut]
    /// The actions whose chords differ from the defaults.
    public private(set) var changed: [String: SettingsChords] = [:]
    /// The chord last taken that another action uses.
    public private(set) var conflict: SettingsShortcutConflict?
    /// Filters the table by an action's title, name or chord.
    public var query = ""
    /// Where a change goes: an action and its chords, `[]` for none, nil for its default
    /// (`keymap.set`).
    @ObservationIgnored public var write: (@MainActor (String, [String]?) -> Void)?

    public init(shortcuts: [SettingsShortcut] = SettingsShortcut.all) {
        self.shortcuts = shortcuts
    }

    /// The chords `[keys]` gives (config.toml's `keys`, as `settings.get` reads it): one
    /// chord, a list, or `[]` for none. Unknown actions and chords that do not read are
    /// left out; nothing is written.
    public func load(_ keys: JSONValue?) {
        conflict = nil
        var changed: [String: SettingsChords] = [:]
        if case .object(let table) = keys {
            for (action, value) in table where shortcut(action) != nil {
                let written: [String]
                switch value {
                case .string(let chord): written = [chord]
                case .array(let list): written = list.compactMap(\.stringValue)
                default: continue
                }
                let chords = written.compactMap(SettingsChord.normalize)
                guard chords.count == written.count else { continue }
                let defaults = shortcut(action)?.defaults ?? []
                guard chords != defaults else { continue }
                changed[action] = SettingsChords(
                    primary: chords.first, others: Array(chords.dropFirst()))
            }
        }
        self.changed = changed
    }

    /// An action by its name.
    public func shortcut(_ action: String) -> SettingsShortcut? {
        shortcuts.first { $0.action == action }
    }

    /// The chords of an action in effect.
    public func chords(_ action: String) -> SettingsChords {
        if let chords = changed[action] { return chords }
        let defaults = shortcut(action)?.defaults ?? []
        return SettingsChords(primary: defaults.first, others: Array(defaults.dropFirst()))
    }

    /// The chord a capture field shows: the one in conflict while it waits, else the one in
    /// effect.
    public func shown(_ action: String) -> String? {
        if let conflict, conflict.action == action { return conflict.chord }
        return chords(action).primary
    }

    /// The action other than `action` that uses `chord`.
    public func usedBy(_ chord: String, except action: String) -> SettingsShortcut? {
        guard let chord = SettingsChord.normalize(chord) else { return nil }
        return shortcuts.first { other in
            other.action != action && chords(other.action).all.contains(chord)
        }
    }

    /// The name of the action whose chord the field of `action` is in conflict with.
    public func conflictTitle(_ action: String) -> String? {
        guard let conflict, conflict.action == action else { return nil }
        return conflict.usedBy.title
    }

    /// The row differs from the default and has a Reset button.
    public func isChanged(_ action: String) -> Bool {
        changed[action] != nil || conflict?.action == action
    }

    /// The chord the capture field took for `action`; nil when Backspace cleared it. A chord
    /// another action uses waits as a conflict; any other takes effect at once.
    public func capture(_ action: String, chord: String?) {
        guard let chord else {
            conflict = nil
            set(action, SettingsChords(primary: nil, others: chords(action).others))
            return
        }
        guard let normal = SettingsChord.normalize(chord) else { return }
        if let other = usedBy(normal, except: action) {
            conflict = SettingsShortcutConflict(action: action, chord: normal, usedBy: other)
            return
        }
        conflict = nil
        take(action, normal)
    }

    /// "Replace": the action in conflict takes the chord, and the other action loses it.
    public func replace() {
        guard let conflict else { return }
        var other = chords(conflict.usedBy.action)
        if other.primary == conflict.chord {
            other.primary = nil
        }
        other.others.removeAll { $0 == conflict.chord }
        set(conflict.usedBy.action, other)
        self.conflict = nil
        take(conflict.action, conflict.chord)
    }

    /// Back to the default chords.
    public func reset(_ action: String) {
        if conflict?.action == action { conflict = nil }
        guard changed[action] != nil else { return }
        changed[action] = nil
        write?(action, nil)
    }

    /// "Reset all…", once confirmed.
    public func resetAll() {
        conflict = nil
        let actions = changed.keys.sorted()
        changed = [:]
        for action in actions { write?(action, nil) }
    }

    /// The shortcuts of a group that the query matches, in the order of 7.1.
    public func visible(in group: SettingsShortcutGroup) -> [SettingsShortcut] {
        let terms = SettingsSearch.terms(query)
        return shortcuts.filter { shortcut in
            shortcut.group == group
                && (terms.isEmpty
                    || SettingsSearch.matches(
                        ([shortcut.title, shortcut.action] + chords(shortcut.action).all)
                            .joined(separator: " "), terms: terms))
        }
    }

    /// The changed primary chords as `KeyBinding`s, for the app's `Keymap`.
    public var bindings: [KeyBinding] {
        changed.keys.sorted().compactMap { action in
            changed[action]?.primary.map { KeyBinding(action: action, chord: $0) }
        }
    }

    private func take(_ action: String, _ chord: String) {
        var chords = chords(action)
        chords.others.removeAll { $0 == chord }
        chords.primary = chord
        set(action, chords)
    }

    private func set(_ action: String, _ chords: SettingsChords) {
        let defaults = shortcut(action)?.defaults ?? []
        let isDefault =
            chords.primary == defaults.first && chords.others == Array(defaults.dropFirst())
        let before = changed[action]
        changed[action] = isDefault ? nil : chords
        if changed[action] != before { write?(action, isDefault ? nil : chords.all) }
    }

    /// `hello`'s keymap with the chords in effect here, so menus and keycaps follow at
    /// once.
    public func applied(to bindings: [KeyBinding]) -> [KeyBinding] {
        bindings.map { binding in
            guard shortcut(binding.action) != nil else { return binding }
            let all = chords(binding.action).all
            return KeyBinding(
                action: binding.action, chord: all.first ?? "",
                chords: all.count > 1 ? all : nil)
        }
    }
}
