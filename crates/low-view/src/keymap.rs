//! The keyboard map (ui-spec.md 7.1): every action by its name (`app.palette`,
//! `session.new`, …) with its title, its group, whether it is one of the app's global keys
//! (**G**: taken wherever focus is, the terminal view included) and its default chords on
//! macOS and on the other platforms.
//!
//! Chords are written as the bridge protocol writes them (the `keymap` row of the `hello`
//! table): modifiers and a key joined by `+`, the modifiers `cmd`, `ctrl`, `alt` and
//! `shift`, the key one lowercase character or a name (`enter`, `esc`, `tab`, `space`,
//! `backspace`, `delete`, `up`, `down`, `left`, `right`, `home`, `end`, `page_up`,
//! `page_down`, `f1` to `f35`).
//!
//! The user's bindings are `[keys]` in `config.toml` (`"app.palette" = "cmd+shift+p"`, a
//! list, or `[]` for none), the one source every frontend reads: [`Keymap::from_config`]
//! lays them over the defaults, and [`Keymap::overrides`] gives back what the table should
//! hold. [`Keymap::conflicts`] and [`Keymap::conflict`] are what Settings › Keybindings
//! shows when a shortcut is already in use.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

/// The platforms whose defaults differ: Mod is Cmd on macOS and Ctrl elsewhere.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Platform {
    Mac,
    /// Windows and Linux.
    #[default]
    Other,
}

impl Platform {
    /// The platform this program was built for.
    pub fn current() -> Platform {
        if cfg!(target_os = "macos") {
            Platform::Mac
        } else {
            Platform::Other
        }
    }
}

/// The modifier keys of a chord.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Mods {
    /// The Command key (macOS only).
    pub cmd: bool,
    pub ctrl: bool,
    /// Alt, or Option on macOS.
    pub alt: bool,
    pub shift: bool,
}

impl Mods {
    pub const NONE: Mods = Mods {
        cmd: false,
        ctrl: false,
        alt: false,
        shift: false,
    };
    pub const CMD: Mods = Mods {
        cmd: true,
        ..Mods::NONE
    };
    pub const CTRL: Mods = Mods {
        ctrl: true,
        ..Mods::NONE
    };
    pub const ALT: Mods = Mods {
        alt: true,
        ..Mods::NONE
    };
    pub const SHIFT: Mods = Mods {
        shift: true,
        ..Mods::NONE
    };

    /// Both sets together.
    pub const fn with(self, other: Mods) -> Mods {
        Mods {
            cmd: self.cmd || other.cmd,
            ctrl: self.ctrl || other.ctrl,
            alt: self.alt || other.alt,
            shift: self.shift || other.shift,
        }
    }

    pub fn is_empty(self) -> bool {
        self == Mods::NONE
    }
}

/// A key on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    /// A key that types a character: a letter (lowercase), a digit, punctuation.
    Char(char),
    Enter,
    Esc,
    Tab,
    Space,
    Backspace,
    /// Forward delete.
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    /// F1 to F35.
    F(u8),
}

impl Key {
    /// The key as a chord writes it.
    pub fn wire(self) -> String {
        let name = match self {
            Key::Char(c) => return c.to_string(),
            Key::F(n) => return format!("f{n}"),
            Key::Enter => "enter",
            Key::Esc => "esc",
            Key::Tab => "tab",
            Key::Space => "space",
            Key::Backspace => "backspace",
            Key::Delete => "delete",
            Key::Up => "up",
            Key::Down => "down",
            Key::Left => "left",
            Key::Right => "right",
            Key::Home => "home",
            Key::End => "end",
            Key::PageUp => "page_up",
            Key::PageDown => "page_down",
        };
        name.to_string()
    }

    /// A key by its name in a chord. The protocol's names, and the other spellings the
    /// macOS app reads (`return`, `escape`, `pageup`, `minus`, …).
    fn parse(s: &str) -> Option<Key> {
        let named = match s {
            "enter" | "return" => Key::Enter,
            "esc" | "escape" => Key::Esc,
            "tab" => Key::Tab,
            "space" => Key::Space,
            "backspace" => Key::Backspace,
            "delete" | "del" => Key::Delete,
            "up" => Key::Up,
            "down" => Key::Down,
            "left" => Key::Left,
            "right" => Key::Right,
            "home" => Key::Home,
            "end" => Key::End,
            "page_up" | "pageup" | "pgup" => Key::PageUp,
            "page_down" | "pagedown" | "pgdn" => Key::PageDown,
            "minus" => Key::Char('-'),
            "plus" => Key::Char('+'),
            "comma" => Key::Char(','),
            "period" => Key::Char('.'),
            "slash" => Key::Char('/'),
            "equal" | "equals" => Key::Char('='),
            _ => {
                let mut chars = s.chars();
                return match (chars.next(), chars.next()) {
                    (Some(c), None) if !c.is_control() && !c.is_whitespace() => Some(Key::Char(c)),
                    (Some('f'), Some(_)) => s[1..]
                        .parse::<u8>()
                        .ok()
                        .filter(|n| (1..=35).contains(n))
                        .map(Key::F),
                    _ => None,
                };
            }
        };
        Some(named)
    }
}

/// A key with its modifiers: `cmd+shift+p`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Chord {
    pub mods: Mods,
    pub key: Key,
}

/// Why a chord could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChordError {
    Empty,
    UnknownModifier(String),
    UnknownKey(String),
}

impl fmt::Display for ChordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChordError::Empty => f.write_str("no key given"),
            ChordError::UnknownModifier(m) => {
                write!(f, "\"{m}\" is not a modifier (cmd, ctrl, alt or shift)")
            }
            ChordError::UnknownKey(k) => write!(f, "\"{k}\" is not a key"),
        }
    }
}

impl std::error::Error for ChordError {}

impl Chord {
    pub const fn new(mods: Mods, key: Key) -> Chord {
        Chord { mods, key }
    }

    /// Read a chord as the protocol writes it. Case and spaces around the parts do not
    /// matter; the last part is the key, `+` included (`ctrl++`).
    pub fn parse(s: &str) -> Result<Chord, ChordError> {
        let s = s.trim().to_lowercase();
        if s.is_empty() {
            return Err(ChordError::Empty);
        }
        let (mods_part, key_part) = if s == "+" {
            ("", "+")
        } else if let Some(head) = s.strip_suffix("++") {
            (head, "+")
        } else {
            match s.rsplit_once('+') {
                Some((head, key)) => (head, key.trim()),
                None => ("", s.as_str()),
            }
        };
        if key_part.is_empty() {
            return Err(ChordError::Empty);
        }
        let key = Key::parse(key_part).ok_or_else(|| ChordError::UnknownKey(key_part.into()))?;
        let mut mods = Mods::NONE;
        for part in mods_part
            .split('+')
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            let m = match part {
                "cmd" | "command" => Mods::CMD,
                "ctrl" | "control" => Mods::CTRL,
                "alt" | "option" | "opt" => Mods::ALT,
                "shift" => Mods::SHIFT,
                other => return Err(ChordError::UnknownModifier(other.into())),
            };
            mods = mods.with(m);
        }
        Ok(Chord { mods, key })
    }

    /// Ctrl+Alt with a letter or digit, which is AltGr on many keyboards: no default uses
    /// it (ui-spec.md 7.1), and Settings › Keybindings can warn about it.
    pub fn is_altgr(&self) -> bool {
        self.mods.ctrl && self.mods.alt && matches!(self.key, Key::Char(c) if c.is_alphanumeric())
    }
}

impl fmt::Display for Chord {
    /// The protocol's form, modifiers in the order `cmd`, `ctrl`, `alt`, `shift`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let m = self.mods;
        for (on, name) in [
            (m.cmd, "cmd"),
            (m.ctrl, "ctrl"),
            (m.alt, "alt"),
            (m.shift, "shift"),
        ] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        f.write_str(&self.key.wire())
    }
}

impl FromStr for Chord {
    type Err = ChordError;

    fn from_str(s: &str) -> Result<Chord, ChordError> {
        Chord::parse(s)
    }
}

/// The groups of the keyboard map, as 7.1 and Settings › Keybindings order them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    General,
    /// The rich view of a session.
    Session,
    /// 7.1 gives the composer's keys (Enter sends, Shift+Enter adds a line) no action
    /// names, so no action is in this group yet.
    Composer,
    Approvals,
}

impl Group {
    pub const ALL: [Group; 4] = [
        Group::General,
        Group::Session,
        Group::Composer,
        Group::Approvals,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Group::General => "General",
            Group::Session => "Session",
            Group::Composer => "Composer",
            Group::Approvals => "Approvals",
        }
    }
}

macro_rules! actions {
    ($($variant:ident => $name:literal, $title:literal, $group:ident, $global:literal,
        mac [$($mac:literal),*], other [$($other:literal),*];)*) => {
        /// An action of the keyboard map (ui-spec.md 7.1).
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Action {
            $($variant),*
        }

        impl Action {
            /// Every action, in the order of 7.1.
            pub const ALL: &'static [Action] = &[$(Action::$variant),*];

            /// The name in `[keys]` and in the protocol: `app.palette`.
            pub fn name(self) -> &'static str {
                match self {
                    $(Action::$variant => $name),*
                }
            }

            /// What it does, as the palette and Settings › Keybindings list it.
            pub fn title(self) -> &'static str {
                match self {
                    $(Action::$variant => $title),*
                }
            }

            pub fn group(self) -> Group {
                match self {
                    $(Action::$variant => Group::$group),*
                }
            }

            /// One of the app's global keys (**G**): it works wherever focus is, in the
            /// terminal view too, where the app takes it before the terminal program.
            pub fn global(self) -> bool {
                match self {
                    $(Action::$variant => $global),*
                }
            }

            /// The default chords as written in 7.1, first the one keycaps show.
            fn default_wire(self, platform: Platform) -> &'static [&'static str] {
                match (self, platform) {
                    $(
                        (Action::$variant, Platform::Mac) => &[$($mac),*],
                        (Action::$variant, Platform::Other) => &[$($other),*],
                    )*
                }
            }
        }
    };
}

actions! {
    Palette => "app.palette", "Command palette", General, true,
        mac ["cmd+k", "cmd+shift+p"], other ["ctrl+k", "ctrl+shift+p"];
    NewSession => "session.new", "New session", General, true,
        mac ["cmd+n"], other ["ctrl+n"];
    NewSessionIn => "session.new_in", "New session in a chosen project", General, true,
        mac ["cmd+shift+n"], other ["ctrl+shift+n"];
    ViewTerminal => "view.terminal", "Rich or terminal view", General, true,
        mac ["f2"], other ["f2"];
    ViewSidebar => "view.sidebar", "Show or hide the sidebar", General, true,
        mac ["cmd+b"], other ["ctrl+b"];
    ViewInspector => "view.inspector", "Show or hide the inspector", General, true,
        mac ["cmd+alt+b"], other ["ctrl+shift+b"];
    InspectorChanges => "inspector.changes", "Open the Review tab", General, true,
        mac ["cmd+shift+d"], other ["ctrl+shift+d"];
    ShowAgents => "view.agents", "Show agents", General, true,
        mac ["cmd+shift+g"], other ["ctrl+shift+g"];
    Switcher => "session.switcher", "Most recent sessions", General, true,
        mac ["ctrl+tab", "ctrl+shift+tab"], other ["ctrl+tab", "ctrl+shift+tab"];
    GotoSession => "session.goto_n", "Session 1 to 9 in the sidebar", General, true,
        mac ["cmd+1", "cmd+2", "cmd+3", "cmd+4", "cmd+5", "cmd+6", "cmd+7", "cmd+8", "cmd+9"],
        other ["ctrl+1", "ctrl+2", "ctrl+3", "ctrl+4", "ctrl+5", "ctrl+6", "ctrl+7", "ctrl+8",
            "ctrl+9"];
    SessionAbove => "session.prev", "Session above", General, true,
        mac ["cmd+shift+["], other ["ctrl+page_up"];
    SessionBelow => "session.next", "Session below", General, true,
        mac ["cmd+shift+]"], other ["ctrl+page_down"];
    NextAttention => "session.next_attention", "Next session that needs you", General, true,
        mac ["cmd+shift+a"], other ["ctrl+shift+a"];
    SearchSessions => "sidebar.search", "Search sessions", General, true,
        mac ["cmd+shift+f"], other ["ctrl+shift+f"];
    Models => "app.models", "Model manager", General, true,
        mac ["cmd+shift+m"], other ["ctrl+shift+m"];
    Usage => "app.usage", "Usage", General, true,
        mac ["cmd+shift+u"], other ["ctrl+shift+u"];
    Settings => "app.settings", "Settings", General, true,
        mac ["cmd+,"], other ["ctrl+,"];
    Shortcuts => "app.shortcuts", "List of shortcuts", General, true,
        mac ["cmd+/"], other ["ctrl+/"];
    NextPane => "app.pane_next", "Next pane", General, true,
        mac ["f6"], other ["f6"];
    PreviousPane => "app.pane_prev", "Previous pane", General, true,
        mac ["shift+f6"], other ["shift+f6"];
    ZoomIn => "app.zoom_in", "Text size: larger", General, true,
        mac ["cmd+="], other ["ctrl+="];
    ZoomOut => "app.zoom_out", "Text size: smaller", General, true,
        mac ["cmd+-"], other ["ctrl+-"];
    ZoomReset => "app.zoom_reset", "Text size: reset", General, true,
        mac ["cmd+0"], other ["ctrl+0"];
    Quit => "app.quit", "Quit", General, true,
        mac ["cmd+q"], other ["ctrl+q"];
    ForkSession => "session.fork", "Fork this session", General, true,
        mac [], other [];
    FocusComposer => "composer.focus", "Go to the composer", Session, false,
        mac ["cmd+l"], other ["ctrl+l"];
    StopTurn => "turn.stop", "Stop the turn", Session, false,
        mac ["esc"], other ["esc"];
    CycleMode => "mode.cycle", "Next permission mode", Session, false,
        mac ["shift+tab"], other ["shift+tab"];
    ToggleReasoning => "reasoning.toggle", "Show or hide reasoning", Session, false,
        mac ["ctrl+t"], other ["ctrl+t"];
    ToggleLastTool => "tool.toggle_last", "Open or close the last tool", Session, false,
        mac ["ctrl+o"], other ["ctrl+o"];
    JumpToLatest => "transcript.latest", "Jump to latest", Session, false,
        mac ["end", "cmd+down"], other ["end", "ctrl+end"];
    PreviousMessage => "transcript.prev_user", "Previous message of yours", Session, false,
        mac ["alt+up"], other ["alt+up"];
    NextMessage => "transcript.next_user", "Next message of yours", Session, false,
        mac ["alt+down"], other ["alt+down"];
    CopyReply => "reply.copy", "Copy the last reply", Session, false,
        mac ["cmd+shift+c"], other ["ctrl+shift+c"];
    Attach => "composer.attach", "Attach files", Session, false,
        mac ["cmd+shift+i"], other ["ctrl+shift+i"];
    GotoFiles => "composer.files", "Go to the attached files", Session, false,
        mac [], other [];
    SendQueuedNow => "queued.send_now", "Send the queued message now", Session, false,
        mac [], other [];
    AllowOnce => "approval.allow_once", "Allow once", Approvals, false,
        mac ["cmd+enter"], other ["ctrl+enter"];
    AllowAlways => "approval.allow_always", "Always allow", Approvals, false,
        mac ["cmd+shift+enter"], other ["ctrl+shift+enter"];
    Deny => "approval.deny", "Deny", Approvals, false,
        mac ["cmd+shift+backspace"], other ["ctrl+shift+backspace"];
}

impl Action {
    /// By its name: `Action::from_name("app.palette")`. An older name still names its
    /// action, so a user's `[keys]` entry keeps working: `composer.attach_image` is
    /// `composer.attach`.
    pub fn from_name(name: &str) -> Option<Action> {
        let name = match name {
            "composer.attach_image" => "composer.attach",
            other => other,
        };
        Action::ALL.iter().copied().find(|a| a.name() == name)
    }

    /// The default chords on a platform, first the one keycaps show.
    pub fn defaults(self, platform: Platform) -> Vec<Chord> {
        self.default_wire(platform)
            .iter()
            .map(|w| Chord::parse(w).expect("a default chord of 7.1 parses"))
            .collect()
    }
}

/// Keys that act only where focus is and have no action name in `[keys]` (7.1's
/// sub-agent table), read without modifiers; the terminal's Agents screen takes them in
/// lower case too. `tests/fixtures/ui/chords.json` holds their spellings, so the macOS app
/// reads and prints them alike.
pub mod local {
    use super::{Chord, Key, Mods};

    const fn key(c: char) -> Chord {
        Chord::new(Mods::NONE, Key::Char(c))
    }

    /// The Agents tab with a sub-agent selected: open its transcript in the sub-agent
    /// sheet (ui-spec.md 6.1.6, 6.18).
    pub const AGENT_TRANSCRIPT: Chord = key('t');
    /// The Agents tab with a sub-agent selected, and the sub-agent sheet: stop it.
    pub const AGENT_STOP: Chord = key('s');
    /// The same places: show it in the chat.
    pub const AGENT_CHAT: Chord = key('c');
    /// The same places: open its log.
    pub const AGENT_LOG: Chord = key('l');
    /// The sub-agent sheet: the previous sub-agent of the turn; on an approval card, the
    /// request before (5.21).
    pub const PREVIOUS: Chord = key('[');
    /// The sub-agent sheet: the next sub-agent of the turn; on an approval card, the next
    /// request.
    pub const NEXT: Chord = key(']');
}

/// A chord bound to more than one action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub chord: Chord,
    /// In the order of 7.1.
    pub actions: Vec<Action>,
}

/// An override that was not applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverrideError {
    /// No action has this name.
    UnknownAction(String),
    BadChord {
        action: Action,
        chord: String,
        error: ChordError,
    },
}

impl fmt::Display for OverrideError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OverrideError::UnknownAction(name) => write!(f, "[keys]: no action is named {name}"),
            OverrideError::BadChord {
                action,
                chord,
                error,
            } => write!(f, "[keys] {}: {chord}: {error}", action.name()),
        }
    }
}

/// The chords in effect: the defaults of a platform, with the user's own over them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keymap {
    platform: Platform,
    chords: BTreeMap<Action, Vec<Chord>>,
}

impl Default for Keymap {
    fn default() -> Self {
        Keymap::new(Platform::current())
    }
}

impl Keymap {
    /// The defaults of 7.1.
    pub fn new(platform: Platform) -> Keymap {
        Keymap {
            platform,
            chords: Action::ALL
                .iter()
                .map(|&a| (a, a.defaults(platform)))
                .collect(),
        }
    }

    /// The defaults with the user's bindings over them: action name to chords, an empty
    /// list leaving the action without a key. Entries that do not parse are left out and
    /// returned, so the rest still apply.
    pub fn with_overrides(
        platform: Platform,
        overrides: &BTreeMap<String, Vec<String>>,
    ) -> (Keymap, Vec<OverrideError>) {
        let mut map = Keymap::new(platform);
        let mut errors = Vec::new();
        for (name, chords) in overrides {
            let Some(action) = Action::from_name(name.trim()) else {
                errors.push(OverrideError::UnknownAction(name.clone()));
                continue;
            };
            let mut parsed = Vec::new();
            let mut ok = true;
            for c in chords {
                match Chord::parse(c) {
                    Ok(chord) => parsed.push(chord),
                    Err(error) => {
                        ok = false;
                        errors.push(OverrideError::BadChord {
                            action,
                            chord: c.clone(),
                            error,
                        });
                    }
                }
            }
            if ok {
                map.set(action, parsed);
            }
        }
        (map, errors)
    }

    /// The defaults with `[keys]` of config.toml over them (`Config::keys`).
    pub fn from_config(
        platform: Platform,
        keys: &BTreeMap<String, low_types::KeyChords>,
    ) -> (Keymap, Vec<OverrideError>) {
        let plain = keys.iter().map(|(k, v)| (k.clone(), v.chords())).collect();
        Keymap::with_overrides(platform, &plain)
    }

    /// The defaults with `[keys]` over them, as `settings.get` gives the configuration
    /// (its `keys`). Anything that does not read leaves the defaults.
    pub fn from_json(platform: Platform, keys: &serde_json::Value) -> Keymap {
        let keys: BTreeMap<String, low_types::KeyChords> =
            serde_json::from_value(keys.clone()).unwrap_or_default();
        Keymap::from_config(platform, &keys).0
    }

    /// What `[keys]` holds for an action once it has these chords: `None` when they are
    /// its defaults, so the entry goes.
    pub fn entry(&self, action: Action) -> Option<Vec<String>> {
        (!self.is_default(action))
            .then(|| self.chords(action).iter().map(Chord::to_string).collect())
    }

    pub fn platform(&self) -> Platform {
        self.platform
    }

    /// An action's chords, first the one keycaps show.
    pub fn chords(&self, action: Action) -> &[Chord] {
        self.chords.get(&action).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The chord keycaps show for an action, if it has one.
    pub fn chord(&self, action: Action) -> Option<Chord> {
        self.chords(action).first().copied()
    }

    /// Give an action these chords (repeats are dropped).
    pub fn set(&mut self, action: Action, chords: Vec<Chord>) {
        let mut unique: Vec<Chord> = Vec::with_capacity(chords.len());
        for c in chords {
            if !unique.contains(&c) {
                unique.push(c);
            }
        }
        self.chords.insert(action, unique);
    }

    /// Back to the default of 7.1.
    pub fn reset(&mut self, action: Action) {
        self.chords.insert(action, action.defaults(self.platform));
    }

    pub fn is_default(&self, action: Action) -> bool {
        self.chords(action) == action.defaults(self.platform).as_slice()
    }

    /// What `[keys]` should hold: the actions whose chords differ from the defaults.
    pub fn overrides(&self) -> BTreeMap<&'static str, Vec<String>> {
        Action::ALL
            .iter()
            .filter(|&&a| !self.is_default(a))
            .map(|&a| {
                let chords = self.chords(a).iter().map(Chord::to_string).collect();
                (a.name(), chords)
            })
            .collect()
    }

    /// The actions a chord is bound to, in the order of 7.1.
    pub fn actions(&self, chord: Chord) -> Vec<Action> {
        Action::ALL
            .iter()
            .copied()
            .filter(|&a| self.chords(a).contains(&chord))
            .collect()
    }

    /// The action a chord runs: the first of 7.1 when several share it.
    pub fn action(&self, chord: Chord) -> Option<Action> {
        self.actions(chord).first().copied()
    }

    /// Every chord bound to more than one action, in the order of the first action.
    pub fn conflicts(&self) -> Vec<Conflict> {
        let mut out: Vec<Conflict> = Vec::new();
        for &a in Action::ALL {
            for &chord in self.chords(a) {
                if out.iter().any(|c| c.chord == chord) {
                    continue;
                }
                let actions = self.actions(chord);
                if actions.len() > 1 {
                    out.push(Conflict { chord, actions });
                }
            }
        }
        out
    }

    /// Another action that `chord` already runs, if giving it to `action` would clash:
    /// what Settings › Keybindings names next to "Replace".
    pub fn conflict(&self, action: Action, chord: Chord) -> Option<Action> {
        self.actions(chord).into_iter().find(|&a| a != action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire(chords: &[Chord]) -> Vec<String> {
        chords.iter().map(Chord::to_string).collect()
    }

    /// 7.1, row by row: the action, its group, G, and the chords on macOS and elsewhere.
    #[test]
    fn the_defaults_are_those_of_the_keyboard_map() {
        type Row = (
            &'static str,
            Group,
            bool,
            &'static [&'static str],
            &'static [&'static str],
        );
        use Group::*;
        let rows: &[Row] = &[
            (
                "app.palette",
                General,
                true,
                &["cmd+k", "cmd+shift+p"],
                &["ctrl+k", "ctrl+shift+p"],
            ),
            ("session.new", General, true, &["cmd+n"], &["ctrl+n"]),
            (
                "session.new_in",
                General,
                true,
                &["cmd+shift+n"],
                &["ctrl+shift+n"],
            ),
            ("view.terminal", General, true, &["f2"], &["f2"]),
            ("view.sidebar", General, true, &["cmd+b"], &["ctrl+b"]),
            (
                "view.inspector",
                General,
                true,
                &["cmd+alt+b"],
                &["ctrl+shift+b"],
            ),
            (
                "inspector.changes",
                General,
                true,
                &["cmd+shift+d"],
                &["ctrl+shift+d"],
            ),
            (
                "view.agents",
                General,
                true,
                &["cmd+shift+g"],
                &["ctrl+shift+g"],
            ),
            (
                "session.switcher",
                General,
                true,
                &["ctrl+tab", "ctrl+shift+tab"],
                &["ctrl+tab", "ctrl+shift+tab"],
            ),
            (
                "session.goto_n",
                General,
                true,
                &[
                    "cmd+1", "cmd+2", "cmd+3", "cmd+4", "cmd+5", "cmd+6", "cmd+7", "cmd+8", "cmd+9",
                ],
                &[
                    "ctrl+1", "ctrl+2", "ctrl+3", "ctrl+4", "ctrl+5", "ctrl+6", "ctrl+7", "ctrl+8",
                    "ctrl+9",
                ],
            ),
            (
                "session.prev",
                General,
                true,
                &["cmd+shift+["],
                &["ctrl+page_up"],
            ),
            (
                "session.next",
                General,
                true,
                &["cmd+shift+]"],
                &["ctrl+page_down"],
            ),
            (
                "session.next_attention",
                General,
                true,
                &["cmd+shift+a"],
                &["ctrl+shift+a"],
            ),
            (
                "sidebar.search",
                General,
                true,
                &["cmd+shift+f"],
                &["ctrl+shift+f"],
            ),
            (
                "app.models",
                General,
                true,
                &["cmd+shift+m"],
                &["ctrl+shift+m"],
            ),
            (
                "app.usage",
                General,
                true,
                &["cmd+shift+u"],
                &["ctrl+shift+u"],
            ),
            ("app.settings", General, true, &["cmd+,"], &["ctrl+,"]),
            ("app.shortcuts", General, true, &["cmd+/"], &["ctrl+/"]),
            ("app.pane_next", General, true, &["f6"], &["f6"]),
            ("app.pane_prev", General, true, &["shift+f6"], &["shift+f6"]),
            ("app.zoom_in", General, true, &["cmd+="], &["ctrl+="]),
            ("app.zoom_out", General, true, &["cmd+-"], &["ctrl+-"]),
            ("app.zoom_reset", General, true, &["cmd+0"], &["ctrl+0"]),
            ("app.quit", General, true, &["cmd+q"], &["ctrl+q"]),
            ("session.fork", General, true, &[], &[]),
            ("composer.focus", Session, false, &["cmd+l"], &["ctrl+l"]),
            ("turn.stop", Session, false, &["esc"], &["esc"]),
            ("mode.cycle", Session, false, &["shift+tab"], &["shift+tab"]),
            ("reasoning.toggle", Session, false, &["ctrl+t"], &["ctrl+t"]),
            ("tool.toggle_last", Session, false, &["ctrl+o"], &["ctrl+o"]),
            (
                "transcript.latest",
                Session,
                false,
                &["end", "cmd+down"],
                &["end", "ctrl+end"],
            ),
            (
                "transcript.prev_user",
                Session,
                false,
                &["alt+up"],
                &["alt+up"],
            ),
            (
                "transcript.next_user",
                Session,
                false,
                &["alt+down"],
                &["alt+down"],
            ),
            (
                "reply.copy",
                Session,
                false,
                &["cmd+shift+c"],
                &["ctrl+shift+c"],
            ),
            (
                "composer.attach",
                Session,
                false,
                &["cmd+shift+i"],
                &["ctrl+shift+i"],
            ),
            ("composer.files", Session, false, &[], &[]),
            ("queued.send_now", Session, false, &[], &[]),
            (
                "approval.allow_once",
                Approvals,
                false,
                &["cmd+enter"],
                &["ctrl+enter"],
            ),
            (
                "approval.allow_always",
                Approvals,
                false,
                &["cmd+shift+enter"],
                &["ctrl+shift+enter"],
            ),
            (
                "approval.deny",
                Approvals,
                false,
                &["cmd+shift+backspace"],
                &["ctrl+shift+backspace"],
            ),
        ];
        assert_eq!(rows.len(), Action::ALL.len());
        let mac = Keymap::new(Platform::Mac);
        let other = Keymap::new(Platform::Other);
        for (&(name, group, global, on_mac, elsewhere), &action) in rows.iter().zip(Action::ALL) {
            assert_eq!(action.name(), name);
            assert_eq!(Action::from_name(name), Some(action));
            assert_eq!(action.group(), group, "{name}");
            assert_eq!(action.global(), global, "{name}");
            assert!(!action.title().is_empty(), "{name}");
            assert_eq!(wire(mac.chords(action)), on_mac.to_vec(), "{name} on macOS");
            assert_eq!(
                wire(other.chords(action)),
                elsewhere.to_vec(),
                "{name} elsewhere"
            );
        }
        assert_eq!(Action::from_name("app.nothing"), None);
        // The composer's keys have no action names in 7.1.
        assert!(Action::ALL.iter().all(|a| a.group() != Group::Composer));
    }

    #[test]
    fn chords_read_and_print_in_the_protocols_syntax() {
        let cases: &[(&str, &str)] = &[
            ("cmd+k", "cmd+k"),
            ("Ctrl+Shift+P", "ctrl+shift+p"),
            ("shift+ctrl+tab", "ctrl+shift+tab"),
            ("alt+cmd+b", "cmd+alt+b"),
            ("esc", "esc"),
            ("escape", "esc"),
            ("return", "enter"),
            ("ctrl+pageup", "ctrl+page_up"),
            ("ctrl+page_down", "ctrl+page_down"),
            ("f35", "f35"),
            ("shift+f6", "shift+f6"),
            ("cmd+,", "cmd+,"),
            ("ctrl+-", "ctrl+-"),
            ("ctrl+minus", "ctrl+-"),
            ("ctrl++", "ctrl++"),
            ("+", "+"),
            (" ctrl + k ", "ctrl+k"),
            ("option+up", "alt+up"),
            ("control+space", "ctrl+space"),
            ("f", "f"),
        ];
        for (input, printed) in cases {
            let chord = Chord::parse(input).unwrap_or_else(|e| panic!("{input}: {e}"));
            assert_eq!(chord.to_string(), *printed, "{input}");
            assert_eq!(printed.parse::<Chord>(), Ok(chord), "{printed} reads back");
        }
        assert_eq!(Chord::parse(""), Err(ChordError::Empty));
        assert_eq!(Chord::parse("ctrl+"), Err(ChordError::Empty));
        assert_eq!(
            Chord::parse("hyper+k"),
            Err(ChordError::UnknownModifier("hyper".into()))
        );
        assert_eq!(
            Chord::parse("ctrl+enterr"),
            Err(ChordError::UnknownKey("enterr".into()))
        );
        assert_eq!(
            Chord::parse("f36"),
            Err(ChordError::UnknownKey("f36".into()))
        );
        assert_eq!(Chord::parse("f0"), Err(ChordError::UnknownKey("f0".into())));
        // `mod` means a different key on each platform, so a chord does not use it.
        assert!(Chord::parse("mod+k").is_err());
    }

    /// `tests/fixtures/ui/chords.json`: the spellings the macOS app reads and prints too.
    #[test]
    fn the_shared_chord_vectors_read_and_print_as_the_file_says() {
        const VECTORS: &str = include_str!("../../../tests/fixtures/ui/chords.json");
        let v: serde_json::Value = serde_json::from_str(VECTORS).expect("chords.json parses");
        let cases = v["chords"].as_array().expect("a list of chords");
        assert!(cases.len() >= 20);
        for case in cases {
            let input = case["input"].as_str().unwrap();
            let got = Chord::parse(input).ok().map(|c| c.to_string());
            assert_eq!(got.as_deref(), case["canonical"].as_str(), "{input:?}");
        }
    }

    /// The local keys of 7.1's sub-agent table print as chords do, and no action of the
    /// keymap has one of them by default.
    #[test]
    fn the_local_keys_are_plain_chords_no_action_takes() {
        use local::*;
        let keys = [
            AGENT_TRANSCRIPT,
            AGENT_STOP,
            AGENT_CHAT,
            AGENT_LOG,
            PREVIOUS,
            NEXT,
        ];
        assert_eq!(wire(&keys), ["t", "s", "c", "l", "[", "]"]);
        for k in keys {
            assert_eq!(Chord::parse(&k.to_string().to_uppercase()), Ok(k));
            for platform in [Platform::Mac, Platform::Other] {
                assert!(Keymap::new(platform).actions(k).is_empty(), "{k}");
            }
        }
    }

    #[test]
    fn no_default_conflicts_or_uses_altgr() {
        for platform in [Platform::Mac, Platform::Other] {
            let map = Keymap::new(platform);
            assert!(map.conflicts().is_empty(), "{platform:?}");
            for &a in Action::ALL {
                for c in map.chords(a) {
                    assert!(!c.is_altgr(), "{} uses {c}", a.name());
                }
            }
        }
        assert!(Chord::parse("ctrl+alt+e").unwrap().is_altgr());
        assert!(!Chord::parse("ctrl+alt+up").unwrap().is_altgr());
    }

    #[test]
    fn overrides_replace_defaults_and_bad_ones_are_reported() {
        let mut overrides = BTreeMap::new();
        overrides.insert("app.palette".to_string(), vec!["ctrl+space".to_string()]);
        overrides.insert("view.terminal".to_string(), vec![]);
        overrides.insert("app.frobnicate".to_string(), vec!["ctrl+f".to_string()]);
        overrides.insert(
            "reply.copy".to_string(),
            vec!["ctrl+shift+c".to_string(), "hyper+c".to_string()],
        );
        let (map, errors) = Keymap::with_overrides(Platform::Other, &overrides);
        assert_eq!(wire(map.chords(Action::Palette)), ["ctrl+space"]);
        assert_eq!(map.chord(Action::ViewTerminal), None);
        // A list with a bad chord is left out whole; the default stays.
        assert!(map.is_default(Action::CopyReply));
        assert_eq!(
            errors,
            [
                OverrideError::UnknownAction("app.frobnicate".into()),
                OverrideError::BadChord {
                    action: Action::CopyReply,
                    chord: "hyper+c".into(),
                    error: ChordError::UnknownModifier("hyper".into()),
                },
            ]
        );
        let held = map.overrides();
        assert_eq!(held.len(), 2);
        assert_eq!(held["app.palette"], ["ctrl+space"]);
        assert!(held["view.terminal"].is_empty());
        // What `overrides` gives back reads back to the same map.
        let again: BTreeMap<String, Vec<String>> =
            held.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        assert_eq!(
            Keymap::with_overrides(Platform::Other, &again),
            (map, vec![])
        );
    }

    #[test]
    fn the_keys_table_of_config_toml_lays_over_the_defaults() {
        use low_types::KeyChords;
        let keys: BTreeMap<String, KeyChords> = toml::from_str(
            "\"app.palette\" = \"cmd+shift+p\"\n\"session.switcher\" = [\"ctrl+tab\", \"alt+tab\"]\n\
             \"turn.stop\" = []\n\"app.nothing\" = \"cmd+x\"\n",
        )
        .unwrap();
        let (map, errors) = Keymap::from_config(Platform::Mac, &keys);
        assert_eq!(wire(map.chords(Action::Palette)), ["cmd+shift+p"]);
        assert_eq!(wire(map.chords(Action::Switcher)), ["ctrl+tab", "alt+tab"]);
        assert_eq!(map.chord(Action::StopTurn), None);
        assert!(map.is_default(Action::Models));
        assert_eq!(errors, [OverrideError::UnknownAction("app.nothing".into())]);
        assert_eq!(map.entry(Action::Palette), Some(vec!["cmd+shift+p".into()]));
        assert_eq!(map.entry(Action::StopTurn), Some(vec![]));
        assert_eq!(map.entry(Action::Models), None);
        // The same table as `settings.get` gives it.
        let json = serde_json::to_value(&keys).unwrap();
        assert_eq!(Keymap::from_json(Platform::Mac, &json), map);
        assert_eq!(
            Keymap::from_json(Platform::Mac, &serde_json::Value::Null),
            Keymap::new(Platform::Mac)
        );
    }

    #[test]
    fn a_chord_in_use_names_the_action_that_has_it() {
        let mut map = Keymap::new(Platform::Other);
        let ctrl_b = Chord::parse("ctrl+b").unwrap();
        assert_eq!(map.action(ctrl_b), Some(Action::ViewSidebar));
        assert_eq!(map.conflict(Action::ViewSidebar, ctrl_b), None);
        assert_eq!(
            map.conflict(Action::ViewTerminal, ctrl_b),
            Some(Action::ViewSidebar)
        );
        map.set(Action::ViewTerminal, vec![ctrl_b, ctrl_b]);
        assert_eq!(map.chords(Action::ViewTerminal), [ctrl_b]);
        assert_eq!(
            map.conflicts(),
            [Conflict {
                chord: ctrl_b,
                actions: vec![Action::ViewTerminal, Action::ViewSidebar],
            }]
        );
        assert_eq!(map.action(ctrl_b), Some(Action::ViewTerminal));
        map.reset(Action::ViewTerminal);
        assert!(map.conflicts().is_empty());
        assert!(map.overrides().is_empty());
    }
}
