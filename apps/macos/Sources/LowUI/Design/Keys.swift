import AppKit
import LowProtocol
import SwiftUI

/// A key and its modifiers, as a keycap shows it on macOS (one keycap per chord, the
/// modifier symbols ⌃ ⌥ ⇧ ⌘ in that order, ui-spec 3.9) and as `KeyBinding.chord` writes it
/// (`cmd+shift+p`).
public struct KeyChord: Hashable, Sendable, CustomStringConvertible {
    /// A key on its own.
    public enum Key: Hashable, Sendable {
        /// A key that types a character: a letter, a digit, punctuation.
        case character(Character)
        case enter
        case escape
        case tab
        case space
        case backspace
        case forwardDelete
        case up
        case down
        case left
        case right
        case home
        case end
        case pageUp
        case pageDown
        /// F1 to F20.
        case function(Int)
    }

    /// The modifier keys of a chord.
    public struct Modifiers: OptionSet, Hashable, Sendable {
        public let rawValue: Int

        public init(rawValue: Int) {
            self.rawValue = rawValue
        }

        public static let control = Modifiers(rawValue: 1)
        public static let option = Modifiers(rawValue: 2)
        public static let shift = Modifiers(rawValue: 4)
        public static let command = Modifiers(rawValue: 8)
    }

    public var key: Key
    public var modifiers: Modifiers

    public init(_ key: Key, _ modifiers: Modifiers = []) {
        self.key = key
        self.modifiers = modifiers
    }

    /// The chord as a macOS keycap shows it: "⌘K", "⇧⌘↩", "Esc", "⌥↑", "F2".
    public var display: String {
        var out = ""
        if modifiers.contains(.control) { out += "⌃" }
        if modifiers.contains(.option) { out += "⌥" }
        if modifiers.contains(.shift) { out += "⇧" }
        if modifiers.contains(.command) { out += "⌘" }
        return out + key.display
    }

    public var description: String { display }

    /// The chord as `KeyBinding.chord` and `[keys]` write it, in their one spelling (the
    /// modifiers cmd, ctrl, alt, shift in that order): "cmd+shift+p", "esc", "f2".
    public var wire: String {
        var parts: [String] = []
        if modifiers.contains(.command) { parts.append("cmd") }
        if modifiers.contains(.control) { parts.append("ctrl") }
        if modifiers.contains(.option) { parts.append("alt") }
        if modifiers.contains(.shift) { parts.append("shift") }
        parts.append(key.wire)
        return parts.joined(separator: "+")
    }

    /// Reads `KeyBinding.chord`; nil when a part is not a known modifier or key.
    public init?(wire: String) {
        var parts = wire.lowercased().split(separator: "+", omittingEmptySubsequences: false)
            .map(String.init)
        // "cmd++": the last key is the plus key.
        if parts.count >= 2, parts.suffix(2) == ["", ""] {
            parts.removeLast(2)
            parts.append("+")
        }
        guard let last = parts.popLast(), let key = Key(wire: last) else { return nil }
        var modifiers: Modifiers = []
        for part in parts {
            switch part {
            case "ctrl", "control": modifiers.insert(.control)
            case "alt", "opt", "option": modifiers.insert(.option)
            case "shift": modifiers.insert(.shift)
            case "cmd", "command", "mod", "super", "meta": modifiers.insert(.command)
            default: return nil
            }
        }
        self.init(key, modifiers)
    }

    /// The key as SwiftUI names it, for `keyboardShortcut`.
    public var keyEquivalent: KeyEquivalent {
        switch key {
        case .character(let c): KeyEquivalent(c)
        case .enter: .return
        case .escape: .escape
        case .tab: .tab
        case .space: .space
        case .backspace: .delete
        case .forwardDelete: .deleteForward
        case .up: .upArrow
        case .down: .downArrow
        case .left: .leftArrow
        case .right: .rightArrow
        case .home: .home
        case .end: .end
        case .pageUp: .pageUp
        case .pageDown: .pageDown
        case .function(let n):
            KeyEquivalent(Character(UnicodeScalar(0xF704 + UInt32(max(1, min(n, 35)) - 1))!))
        }
    }

    /// The modifiers as SwiftUI names them.
    public var eventModifiers: EventModifiers {
        var out: EventModifiers = []
        if modifiers.contains(.control) { out.insert(.control) }
        if modifiers.contains(.option) { out.insert(.option) }
        if modifiers.contains(.shift) { out.insert(.shift) }
        if modifiers.contains(.command) { out.insert(.command) }
        return out
    }

    /// The chord of a key press, for capturing a shortcut; nil for a press of a key that
    /// cannot be bound (a bare modifier).
    public init?(key: KeyEquivalent, modifiers: EventModifiers) {
        guard let k = Key(keyEquivalent: key) else { return nil }
        var mods: Modifiers = []
        if modifiers.contains(.control) { mods.insert(.control) }
        if modifiers.contains(.option) { mods.insert(.option) }
        if modifiers.contains(.shift) { mods.insert(.shift) }
        if modifiers.contains(.command) { mods.insert(.command) }
        self.init(k, mods)
    }

    /// The chord of a key-down event, before the menus see it; nil for keys that cannot be
    /// bound.
    public init?(event: NSEvent) {
        // The key without any modifier, Shift included: ⇧⌘[ rather than ⇧⌘{.
        guard event.type == .keyDown,
            let characters = event.characters(byApplyingModifiers: [])
                ?? event.charactersIgnoringModifiers,
            let scalar = characters.unicodeScalars.first
        else { return nil }
        let key: Key
        switch Int(scalar.value) {
        case 0x0D, 0x03: key = .enter
        case 0x1B: key = .escape
        case 0x09, 0x19: key = .tab
        case 0x20: key = .space
        case 0x7F, 0x08: key = .backspace
        case NSDeleteFunctionKey: key = .forwardDelete
        case NSUpArrowFunctionKey: key = .up
        case NSDownArrowFunctionKey: key = .down
        case NSLeftArrowFunctionKey: key = .left
        case NSRightArrowFunctionKey: key = .right
        case NSHomeFunctionKey: key = .home
        case NSEndFunctionKey: key = .end
        case NSPageUpFunctionKey: key = .pageUp
        case NSPageDownFunctionKey: key = .pageDown
        case NSF1FunctionKey...NSF20FunctionKey:
            key = .function(Int(scalar.value) - NSF1FunctionKey + 1)
        case 0x21...0x7E, 0xA0...0xF6FF:
            key = .character(Character(characters.lowercased()))
        default:
            return nil
        }
        var mods: Modifiers = []
        let flags = event.modifierFlags
        if flags.contains(.control) { mods.insert(.control) }
        if flags.contains(.option) { mods.insert(.option) }
        if flags.contains(.shift) { mods.insert(.shift) }
        if flags.contains(.command) { mods.insert(.command) }
        self.init(key, mods)
    }
}

extension KeyChord.Key {
    /// The key on a keycap: letters in capitals, ↩ for Return, words for named keys.
    public var display: String {
        switch self {
        case .character(let c): c == "-" ? "−" : String(c).uppercased()
        case .enter: "↩"
        case .escape: "Esc"
        case .tab: "Tab"
        case .space: "Space"
        case .backspace: "⌫"
        case .forwardDelete: "⌦"
        case .up: "↑"
        case .down: "↓"
        case .left: "←"
        case .right: "→"
        case .home: "Home"
        case .end: "End"
        case .pageUp: "Page Up"
        case .pageDown: "Page Down"
        case .function(let n): "F\(n)"
        }
    }

    /// The key as `KeyBinding.chord` writes it.
    public var wire: String {
        switch self {
        case .character(let c): String(c).lowercased()
        case .enter: "enter"
        case .escape: "esc"
        case .tab: "tab"
        case .space: "space"
        case .backspace: "backspace"
        case .forwardDelete: "delete"
        case .up: "up"
        case .down: "down"
        case .left: "left"
        case .right: "right"
        case .home: "home"
        case .end: "end"
        case .pageUp: "page_up"
        case .pageDown: "page_down"
        case .function(let n): "f\(n)"
        }
    }

    init?(wire: String) {
        switch wire {
        case "enter", "return": self = .enter
        case "esc", "escape": self = .escape
        case "tab": self = .tab
        case "space": self = .space
        case "backspace": self = .backspace
        case "delete", "del": self = .forwardDelete
        case "up": self = .up
        case "down": self = .down
        case "left": self = .left
        case "right": self = .right
        case "home": self = .home
        case "end": self = .end
        case "pageup", "page_up", "pgup": self = .pageUp
        case "pagedown", "page_down", "pgdn": self = .pageDown
        case "minus": self = .character("-")
        case "plus": self = .character("+")
        case "comma": self = .character(",")
        case "period": self = .character(".")
        case "slash": self = .character("/")
        case "equal", "equals": self = .character("=")
        default:
            if wire.count == 1, let c = wire.first {
                self = .character(c)
            } else if wire.hasPrefix("f"), let n = Int(wire.dropFirst()), (1...35).contains(n) {
                self = .function(n)
            } else {
                return nil
            }
        }
    }

    init?(keyEquivalent key: KeyEquivalent) {
        switch key {
        case .return: self = .enter
        case .escape: self = .escape
        case .tab: self = .tab
        case .space: self = .space
        case .delete: self = .backspace
        case .deleteForward: self = .forwardDelete
        case .upArrow: self = .up
        case .downArrow: self = .down
        case .leftArrow: self = .left
        case .rightArrow: self = .right
        case .home: self = .home
        case .end: self = .end
        case .pageUp: self = .pageUp
        case .pageDown: self = .pageDown
        default:
            let scalar = key.character.unicodeScalars.first?.value ?? 0
            if (0xF704...0xF717).contains(scalar) {
                self = .function(Int(scalar - 0xF704) + 1)
            } else if (0xF700...0xF8FF).contains(scalar) || scalar < 0x20 {
                return nil
            } else {
                self = .character(Character(key.character.lowercased()))
            }
        }
    }
}

/// The actions of the keyboard map (ui-spec 7.1) that the app shows a shortcut for, by
/// their action names, with their default macOS chords.
public enum KeyAction: String, CaseIterable, Hashable, Sendable {
    case palette = "app.palette"
    case newSession = "session.new"
    case newSessionIn = "session.new_in"
    case viewTerminal = "view.terminal"
    case sidebar = "view.sidebar"
    case inspector = "view.inspector"
    case changes = "inspector.changes"
    /// "Show agents" (plan-parallel-agents 4.12): the inspector on Agents; again, it closes.
    case agents = "view.agents"
    case switcher = "session.switcher"
    case previousSession = "session.prev"
    case nextSession = "session.next"
    case nextAttention = "session.next_attention"
    case searchSessions = "sidebar.search"
    case models = "app.models"
    case usage = "app.usage"
    case settings = "app.settings"
    case shortcuts = "app.shortcuts"
    case nextPane = "app.pane_next"
    case previousPane = "app.pane_prev"
    case zoomIn = "app.zoom_in"
    case zoomOut = "app.zoom_out"
    case zoomReset = "app.zoom_reset"
    case quit = "app.quit"
    case focusComposer = "composer.focus"
    case stopTurn = "turn.stop"
    case cycleMode = "mode.cycle"
    case toggleReasoning = "reasoning.toggle"
    case toggleLastTool = "tool.toggle_last"
    case latest = "transcript.latest"
    case previousUserMessage = "transcript.prev_user"
    case nextUserMessage = "transcript.next_user"
    case copyReply = "reply.copy"
    /// `composer.attach`, "Attach files" (`composer.attach_image` is its older name).
    case attachFiles = "composer.attach"
    case allowOnce = "approval.allow_once"
    case allowAlways = "approval.allow_always"
    case deny = "approval.deny"

    /// The first macOS chord of 7.1.
    public var defaultChord: KeyChord {
        switch self {
        case .palette: KeyChord(.character("k"), .command)
        case .newSession: KeyChord(.character("n"), .command)
        case .newSessionIn: KeyChord(.character("n"), [.shift, .command])
        case .viewTerminal: KeyChord(.function(2))
        case .sidebar: KeyChord(.character("b"), .command)
        case .inspector: KeyChord(.character("b"), [.option, .command])
        case .changes: KeyChord(.character("d"), [.shift, .command])
        case .agents: KeyChord(.character("g"), [.shift, .command])
        case .switcher: KeyChord(.tab, .control)
        case .previousSession: KeyChord(.character("["), [.shift, .command])
        case .nextSession: KeyChord(.character("]"), [.shift, .command])
        case .nextAttention: KeyChord(.character("a"), [.shift, .command])
        case .searchSessions: KeyChord(.character("f"), [.shift, .command])
        case .models: KeyChord(.character("m"), [.shift, .command])
        case .usage: KeyChord(.character("u"), [.shift, .command])
        case .settings: KeyChord(.character(","), .command)
        case .shortcuts: KeyChord(.character("/"), .command)
        case .nextPane: KeyChord(.function(6))
        case .previousPane: KeyChord(.function(6), .shift)
        case .zoomIn: KeyChord(.character("="), .command)
        case .zoomOut: KeyChord(.character("-"), .command)
        case .zoomReset: KeyChord(.character("0"), .command)
        case .quit: KeyChord(.character("q"), .command)
        case .focusComposer: KeyChord(.character("l"), .command)
        case .stopTurn: KeyChord(.escape)
        case .cycleMode: KeyChord(.tab, .shift)
        case .toggleReasoning: KeyChord(.character("t"), .control)
        case .toggleLastTool: KeyChord(.character("o"), .control)
        case .latest: KeyChord(.end)
        case .previousUserMessage: KeyChord(.up, .option)
        case .nextUserMessage: KeyChord(.down, .option)
        case .copyReply: KeyChord(.character("c"), [.shift, .command])
        case .attachFiles: KeyChord(.character("i"), [.shift, .command])
        case .allowOnce: KeyChord(.enter, .command)
        case .allowAlways: KeyChord(.enter, [.shift, .command])
        case .deny: KeyChord(.backspace, [.shift, .command])
        }
    }

    /// The second macOS chord of 7.1, where there is one.
    public var alternateChord: KeyChord? {
        switch self {
        case .palette: KeyChord(.character("p"), [.shift, .command])
        case .switcher: KeyChord(.tab, [.control, .shift])
        case .latest: KeyChord(.down, .command)
        default: nil
        }
    }
}

/// The chords in effect: the defaults of 7.1, with the user's bindings from
/// `Hello.keymap` over them.
public struct Keymap: Hashable, Sendable {
    /// Chords by action name, where the user changed them.
    public var overrides: [String: KeyChord]

    public init(_ bindings: [KeyBinding] = []) {
        var overrides: [String: KeyChord] = [:]
        for binding in bindings {
            guard let chord = KeyChord(wire: binding.chord) else { continue }
            // `hello` lists every action; one still on its default chords is no override.
            if let action = KeyAction(rawValue: binding.action), chord == action.defaultChord,
                (binding.chords?.dropFirst().first).flatMap(KeyChord.init(wire:))
                    == action.alternateChord
            {
                continue
            }
            overrides[binding.action] = chord
        }
        self.overrides = overrides
    }

    /// The chord of an action.
    public func chord(_ action: KeyAction) -> KeyChord {
        overrides[action.rawValue] ?? action.defaultChord
    }
}

private struct KeymapKey: EnvironmentKey {
    static let defaultValue = Keymap()
}

extension EnvironmentValues {
    /// The chords keycaps and tooltips show.
    public var keymap: Keymap {
        get { self[KeymapKey.self] }
        set { self[KeymapKey.self] = newValue }
    }
}

/// What a keycap shows: the chord of an action of the keyboard map, or a key written out
/// ("1" on a question's option).
public enum KeycapLabel: Hashable, Sendable, ExpressibleByStringLiteral {
    case action(KeyAction)
    case chord(KeyChord)
    case text(String)

    public init(stringLiteral value: String) {
        self = .text(value)
    }

    /// The text on the keycap.
    public func text(_ keymap: Keymap) -> String {
        switch self {
        case .action(let action): keymap.chord(action).display
        case .chord(let chord): chord.display
        case .text(let text): text
        }
    }
}
