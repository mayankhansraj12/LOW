import AppKit
import LowProtocol

/// A key press in the terminal view, as much of it as the decision needs.
public struct TermPress: Hashable, Sendable, CustomStringConvertible {
    public enum Key: Hashable, Sendable {
        /// A key that types a character, as it is without modifiers, in lower case.
        case character(Character)
        case enter
        case escape
        case tab
        case space
        case backspace
        case forwardDelete
        case insert
        case up
        case down
        case left
        case right
        case home
        case end
        case pageUp
        case pageDown
        /// F1 to F35.
        case function(Int)
    }

    public var key: Key
    public var modifiers: KeyChord.Modifiers

    public init(_ key: Key, _ modifiers: KeyChord.Modifiers = []) {
        self.key = key
        self.modifiers = modifiers
    }

    /// The press as the keymap names chords; nil for keys no action can be bound to
    /// (Insert, F21 and above).
    public var chord: KeyChord? {
        let k: KeyChord.Key
        switch key {
        case .character(let c): k = .character(c)
        case .enter: k = .enter
        case .escape: k = .escape
        case .tab: k = .tab
        case .space: k = .space
        case .backspace: k = .backspace
        case .forwardDelete: k = .forwardDelete
        case .insert: return nil
        case .up: k = .up
        case .down: k = .down
        case .left: k = .left
        case .right: k = .right
        case .home: k = .home
        case .end: k = .end
        case .pageUp: k = .pageUp
        case .pageDown: k = .pageDown
        case .function(let n):
            guard (1...20).contains(n) else { return nil }
            k = .function(n)
        }
        return KeyChord(k, modifiers)
    }

    public var description: String {
        if let chord { return chord.display }
        return KeyChord.Modifiers.symbols(modifiers) + "\(key)"
    }

    /// The press of a key-down event; nil for a key that is none of these.
    public init?(event: NSEvent) {
        guard event.type == .keyDown else { return nil }
        // Named keys as AppKit reports them; other keys as they are without any modifier,
        // Shift included, so Ctrl+Shift+A is A with Ctrl and Shift.
        let ignoring = event.charactersIgnoringModifiers ?? ""
        let named = ignoring.unicodeScalars.first.map {
            $0.value < 0x20 || $0.value == 0x7F || (0xF700...0xF8FF).contains($0.value)
        }
        let characters =
            named == true ? ignoring : event.characters(byApplyingModifiers: []) ?? ignoring
        guard let scalar = characters.unicodeScalars.first else { return nil }
        let key: Key
        switch Int(scalar.value) {
        case 0x0D, 0x03: key = .enter
        case 0x1B: key = .escape
        case 0x09, 0x19: key = .tab
        case 0x20: key = .space
        case 0x7F, 0x08: key = .backspace
        case NSDeleteFunctionKey: key = .forwardDelete
        case NSInsertFunctionKey, NSHelpFunctionKey: key = .insert
        case NSUpArrowFunctionKey: key = .up
        case NSDownArrowFunctionKey: key = .down
        case NSLeftArrowFunctionKey: key = .left
        case NSRightArrowFunctionKey: key = .right
        case NSHomeFunctionKey: key = .home
        case NSEndFunctionKey: key = .end
        case NSPageUpFunctionKey: key = .pageUp
        case NSPageDownFunctionKey: key = .pageDown
        case NSF1FunctionKey...NSF35FunctionKey:
            key = .function(Int(scalar.value) - NSF1FunctionKey + 1)
        case 0x21...0x7E, 0xA0...0xF6FF, 0xF900...:
            key = .character(Character(characters.lowercased()))
        default:
            return nil
        }
        var mods: KeyChord.Modifiers = []
        let flags = event.modifierFlags
        if flags.contains(.control) { mods.insert(.control) }
        if flags.contains(.option) { mods.insert(.option) }
        if flags.contains(.shift) { mods.insert(.shift) }
        if flags.contains(.command) { mods.insert(.command) }
        self.init(key, mods)
    }
}

extension KeyChord.Modifiers {
    static func symbols(_ m: KeyChord.Modifiers) -> String {
        (m.contains(.control) ? "⌃" : "") + (m.contains(.option) ? "⌥" : "")
            + (m.contains(.shift) ? "⇧" : "") + (m.contains(.command) ? "⌘" : "")
    }
}

/// Which keys the terminal view keeps (ui-spec 6.2, Input; 7.1). With focus in the grid
/// every key goes to the terminal program, except the app's global keys (G in 7.1), which
/// the app takes first, and every Cmd chord, which stays with the app on macOS.
///
/// | Press | Goes to |
/// |---|---|
/// | A G key, as the keymap binds it (and its second chord where it has one): ⌘K, ⇧⌘P, ⌘N, ⇧⌘N, F2, ⌘B, ⌥⌘B, ⇧⌘D, ⌃Tab, ⌃⇧Tab, ⌘1…⌘9, ⇧⌘[, ⇧⌘], ⇧⌘A, ⇧⌘F, ⇧⌘M, ⌘,, ⌘/, F6, ⇧F6, ⌘=, ⌘−, ⌘0, ⌘Q | the app |
/// | Any other Cmd chord (⌘C, ⌘V, ⌘A, ...) | the app (its Edit menu copies, pastes, selects) |
/// | Enter, Esc, Tab, Backspace, Delete, Insert, Home, End, Page Up/Down, arrows, F1 to F35 | that key, with Shift, Ctrl and Alt |
/// | Shift+Tab | `back_tab` with Shift, as terminals send it |
/// | Shift+Enter | Enter with Alt, the terminal program's new-line key |
/// | Ctrl with a character or Space | that character, lower case, with Ctrl (and Alt, Shift) |
/// | A character or Space without Ctrl, and any key while an input method composes | the input method: what it commits is typed |
public enum TermKeys {
    public enum Route: Hashable, Sendable {
        /// The app's: the menus and the window's monitors act on it.
        case app
        /// A key for the terminal program.
        case key(TermKey)
        /// For the input method; the text it inserts goes on as `committed(_:typed:)` says.
        case text
    }

    /// The chords of the G actions of 7.1, as the keymap binds them, with their second
    /// chords where the user left the first alone, and Session 1 to 9.
    public static func appChords(_ keymap: Keymap) -> Set<KeyChord> {
        var out: Set<KeyChord> = []
        for action in AppMenu.globalActions {
            let chord = keymap.chord(action)
            out.insert(chord)
            if keymap.overrides[action.rawValue] == nil, let second = action.alternateChord {
                out.insert(second)
            }
            // The switcher goes backwards with Shift (⌃⇧Tab).
            if action == .switcher {
                out.insert(KeyChord(chord.key, chord.modifiers.union(.shift)))
            }
        }
        for n in 1...9 { out.insert(KeyChord(.character(Character(String(n))), .command)) }
        return out
    }

    /// Where a press goes. `composing`: an input method holds marked text.
    public static func route(
        _ press: TermPress, keymap: Keymap = Keymap(), composing: Bool = false,
        appChords: Set<KeyChord>? = nil
    ) -> Route {
        if press.modifiers.contains(.command) { return .app }
        if let chord = press.chord, (appChords ?? Self.appChords(keymap)).contains(chord) {
            return .app
        }
        if composing { return .text }
        var mods = press.modifiers
        let code: KeyCode
        var ch: String?
        var n: Int?
        switch press.key {
        case .enter:
            code = .enter
            if mods.contains(.shift) && !mods.contains(.control) {
                mods.remove(.shift)
                mods.insert(.option)
            }
        case .tab: code = mods.contains(.shift) ? .backTab : .tab
        case .escape: code = .esc
        case .backspace: code = .backspace
        case .forwardDelete: code = .delete
        case .insert: code = .insert
        case .up: code = .up
        case .down: code = .down
        case .left: code = .left
        case .right: code = .right
        case .home: code = .home
        case .end: code = .end
        case .pageUp: code = .pageUp
        case .pageDown: code = .pageDown
        case .function(let k):
            guard (1...35).contains(k) else { return .text }
            code = .f
            n = k
        case .space:
            guard mods.contains(.control) else { return .text }
            code = .char
            ch = " "
        case .character(let c):
            guard mods.contains(.control) else { return .text }
            let lower = String(c).lowercased()
            guard lower.unicodeScalars.count == 1,
                let scalar = lower.unicodeScalars.first,
                scalar.properties.generalCategory != .control
            else { return .text }
            code = .char
            ch = lower
        }
        return .key(TermKey(code, ch: ch, n: n, mods: wire(mods)))
    }

    /// The modifiers as `term.input` writes them: shift, ctrl, alt.
    public static func wire(_ m: KeyChord.Modifiers) -> [KeyMod] {
        var out: [KeyMod] = []
        if m.contains(.shift) { out.append(.shift) }
        if m.contains(.control) { out.append(.ctrl) }
        if m.contains(.option) { out.append(.alt) }
        return out
    }

    /// What text from the input method sends. One character typed straight from a key
    /// (`typed`, no composition before it) is that key; anything else (a dead key's
    /// result, an input method's commit) is `text`, which the host types or inserts.
    public static func committed(_ text: String, typed: Bool) -> TermInput? {
        guard !text.isEmpty else { return nil }
        let scalars = text.unicodeScalars
        if scalars.allSatisfy({ $0.properties.generalCategory == .control }) { return nil }
        if typed, scalars.count == 1 { return .key(.char(text)) }
        return .text(text)
    }
}
