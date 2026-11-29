//! Input handling: keys -> composer edits, engine ops and UI actions.

use crate::composer::Composer;
use crate::render::RenderCache;
use crate::style::Palette;
use crate::{OpSender, TuiExit, UiPrefs};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use low_core::commands::{self, UserCommand};
use low_types::{Decision, Level, Op, Pending, Snapshot};
use low_view::AppState;
use low_view::keymap::{Action, Chord, Key, Keymap, Mods, Platform};
use low_view::slash::{self, UiCommand};
use std::path::PathBuf;

/// The actions of the keyboard map the terminal interface knows; their keys come from the
/// keymap (`[keys]` in config.toml), so a rebinding there changes them here too.
pub const ACTIONS: &[Action] = &[
    Action::StopTurn,
    Action::CycleMode,
    Action::ToggleReasoning,
    Action::ToggleLastTool,
    Action::JumpToLatest,
    Action::Shortcuts,
];

/// A key press as the keymap writes chords. The terminal reports Command only where it
/// passes the Super key on (the kitty keyboard protocol); elsewhere a chord with `cmd`
/// never comes.
pub fn chord_of(key: &KeyEvent) -> Option<Chord> {
    let m = key.modifiers;
    let mut mods = Mods {
        cmd: m.contains(KeyModifiers::SUPER),
        ctrl: m.contains(KeyModifiers::CONTROL),
        alt: m.contains(KeyModifiers::ALT),
        shift: m.contains(KeyModifiers::SHIFT),
    };
    let k = match key.code {
        KeyCode::Char(' ') => Key::Space,
        KeyCode::Char(c) => {
            if c.is_uppercase() {
                mods.shift = true;
            }
            Key::Char(c.to_lowercase().next()?)
        }
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Tab => Key::Tab,
        KeyCode::BackTab => {
            mods.shift = true;
            Key::Tab
        }
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Delete => Key::Delete,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::F(n) if (1..=35).contains(&n) => Key::F(n),
        _ => return None,
    };
    Some(Chord::new(mods, k))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modal {
    Help,
}

pub struct App {
    pub state: AppState,
    pub composer: Composer,
    pub pal: Palette,
    pub cache: RenderCache,
    /// Lines scrolled up from the bottom (0 = follow).
    pub scroll: usize,
    pub modal: Option<Modal>,
    pub spinner: usize,
    pub exit: Option<TuiExit>,
    pub cwd_label: String,
    pub transcript_height: u16,
    pub themes_dir: PathBuf,
    pub prefs: UiPrefs,
    pub prefs_file: PathBuf,
    pub auto_allowed: bool,
    pub gui_available: bool,
    /// Providers whose requests use the user's ChatGPT plan (Sign in with ChatGPT).
    pub plans: Vec<crate::PlanAccount>,
    /// The chords in effect: the defaults with `[keys]` over them.
    pub keymap: Keymap,
    /// The user's own commands (`<config>/commands`, and the folder's when trusted).
    pub commands: Vec<UserCommand>,
    /// The transcript's window as last drawn.
    pub view_info: crate::TranscriptView,
}

impl App {
    /// The ChatGPT plan account the session's model uses, if it uses one.
    pub fn plan(&self) -> Option<&crate::PlanAccount> {
        let provider = self.state.model.split('/').next().unwrap_or("");
        self.plans.iter().find(|p| p.provider == provider)
    }

    pub fn new(snap: &Snapshot, pal: Palette, opts: &crate::TuiOptions) -> Self {
        Self::with_state(AppState::new(snap, opts.prefs.show_thinking), pal, opts)
    }

    /// The interface for a session state built elsewhere (another view of the session).
    pub fn with_state(state: AppState, pal: Palette, opts: &crate::TuiOptions) -> Self {
        let home = std::env::home_dir();
        let cwd = state.session.cwd.clone();
        let cwd_label = match home.and_then(|h| {
            std::path::Path::new(&cwd)
                .strip_prefix(&h)
                .ok()
                .map(|p| p.display().to_string())
        }) {
            Some(rest) => format!("~/{rest}"),
            None => cwd,
        };
        Self {
            state,
            composer: Composer::new(),
            pal,
            cache: RenderCache::default(),
            scroll: 0,
            modal: None,
            spinner: 0,
            exit: None,
            cwd_label,
            transcript_height: 20,
            themes_dir: opts.themes_dir.clone(),
            prefs: opts.prefs.clone(),
            prefs_file: opts.prefs_file.clone(),
            auto_allowed: opts.auto_allowed,
            gui_available: opts.gui_available,
            plans: Vec::new(),
            keymap: Keymap::new(Platform::current()),
            commands: Vec::new(),
            view_info: Default::default(),
        }
    }

    /// Run an action of the keymap the interface knows. `false` when it does nothing now,
    /// so the key goes on to its built-in meaning (End moves in a message being typed).
    fn run(&mut self, action: Action, h: &dyn OpSender) -> bool {
        match action {
            Action::StopTurn => {
                if self.state.busy {
                    h.send(Op::Interrupt);
                } else {
                    self.composer.clear();
                }
            }
            Action::CycleMode => {
                // The session says whether it offers auto mode; the options are the fallback.
                let auto = self.state.auto_allowed.unwrap_or(self.auto_allowed);
                let next = self.state.mode.next(auto);
                h.send(Op::SetMode { mode: next });
            }
            Action::ToggleReasoning => {
                self.state.toggle_thinking();
                self.prefs.show_thinking = self.state.show_thinking;
                self.save_prefs();
            }
            Action::ToggleLastTool => self.state.toggle_last_tool(),
            Action::JumpToLatest if self.composer.is_empty() => self.scroll = 0,
            Action::Shortcuts => self.modal = Some(Modal::Help),
            _ => return false,
        }
        true
    }

    /// The commands Tab completes: the built-in ones, then the user's.
    fn completions(&self, prefix: &str) -> Vec<String> {
        let mut out: Vec<String> = slash::completions(prefix)
            .iter()
            .map(|c| c.0.to_string())
            .collect();
        // Built-in names are not among the user's (`TuiSession::set_commands`).
        out.extend(
            self.commands
                .iter()
                .map(|c| c.name.clone())
                .filter(|n| n.starts_with(prefix)),
        );
        out
    }

    fn save_prefs(&self) {
        self.prefs.save(&self.prefs_file);
    }

    pub fn on_paste(&mut self, text: &str) {
        if self
            .state
            .pending
            .front()
            .is_some_and(|p| matches!(p, Pending::Approval(_)))
        {
            return;
        }
        self.composer.insert_str(text);
    }

    pub fn on_key(&mut self, key: KeyEvent, h: &dyn OpSender) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);

        if self.modal.is_some() {
            self.modal = None;
            return;
        }

        // Approval prompts take the keyboard.
        if let Some(Pending::Approval(r)) = self.state.pending.front().cloned() {
            let is_plan = r.kind == low_types::ToolKind::Meta;
            let decision = match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    Some(Decision::AllowOnce)
                }
                KeyCode::Char('a') | KeyCode::Char('A') => Some(Decision::AllowSession),
                KeyCode::Char('n') | KeyCode::Char('N') => Some(Decision::Deny { feedback: None }),
                KeyCode::Esc => {
                    h.send(Op::Interrupt);
                    self.state.pending.pop_front();
                    return;
                }
                KeyCode::Char('c') if ctrl => {
                    h.send(Op::Interrupt);
                    self.state.pending.pop_front();
                    return;
                }
                _ => None,
            };
            if let Some(d) = decision {
                let label = match (&d, is_plan) {
                    (Decision::AllowOnce, false) => "allowed once",
                    (Decision::AllowSession, false) => "allowed for this session",
                    (Decision::Deny { .. }, false) => "denied",
                    (Decision::Deny { .. }, true) => "keep planning",
                    (_, true) => "plan approved",
                    _ => "",
                };
                let from = r
                    .agent
                    .as_deref()
                    .map(|a| format!(" (sub-agent: {a})"))
                    .unwrap_or_default();
                self.state
                    .note(Level::Info, format!("{}{from} · {label}", r.title));
                h.send(Op::Approval {
                    request: r.id,
                    decision: d,
                });
                self.state.pending.pop_front();
            }
            return;
        }

        // The keymap first: its chords for the actions the interface knows.
        if let Some(chord) = chord_of(&key)
            && let Some(action) = self
                .keymap
                .actions(chord)
                .into_iter()
                .find(|a| ACTIONS.contains(a))
            && self.run(action, h)
        {
            return;
        }

        match key.code {
            KeyCode::Enter if alt => self.composer.newline(),
            KeyCode::Char('j') if ctrl => self.composer.newline(),
            KeyCode::Enter => self.submit(h),
            KeyCode::Char('c') if ctrl => {
                if self.state.busy {
                    h.send(Op::Interrupt);
                } else if !self.composer.is_empty() {
                    self.composer.clear();
                } else {
                    self.exit = Some(TuiExit::Quit);
                }
            }
            KeyCode::Char('d') if ctrl => {
                if self.composer.is_empty() {
                    self.exit = Some(TuiExit::Quit);
                } else {
                    self.composer.delete();
                }
            }
            KeyCode::Char('l') if ctrl => self.cache.clear(),
            KeyCode::Char('a') if ctrl => self.composer.home(),
            KeyCode::Char('e') if ctrl => self.composer.end(),
            KeyCode::Char('w') if ctrl => self.composer.delete_word(),
            KeyCode::Char('u') if ctrl => self.composer.delete_to_start(),
            KeyCode::Backspace if alt => self.composer.delete_word(),
            KeyCode::F(1) => self.modal = Some(Modal::Help),
            KeyCode::Char('?') if self.composer.is_empty() => self.modal = Some(Modal::Help),
            KeyCode::Char(c) if !ctrl => {
                // Numbers pick an option when a question is open and nothing is typed.
                if let Some(Pending::Ask(q)) = self.state.pending.front().cloned()
                    && self.composer.is_empty()
                    && let Some(d) = c.to_digit(10)
                    && d >= 1
                    && (d as usize) <= q.options.len()
                {
                    let answer = q.options[d as usize - 1].clone();
                    h.send(Op::AskAnswer {
                        request: q.id,
                        answer,
                    });
                    self.state.pending.pop_front();
                    return;
                }
                self.composer.insert_char(c);
            }
            KeyCode::Backspace => self.composer.backspace(),
            KeyCode::Delete => self.composer.delete(),
            KeyCode::Left if ctrl || alt => self.composer.word_left(),
            KeyCode::Right if ctrl || alt => self.composer.word_right(),
            KeyCode::Left => self.composer.left(),
            KeyCode::Right => self.composer.right(),
            KeyCode::Home => self.composer.home(),
            KeyCode::End => self.composer.end(),
            KeyCode::Up if ctrl => self.scroll += 3,
            KeyCode::Down if ctrl => self.scroll = self.scroll.saturating_sub(3),
            KeyCode::Up => {
                self.composer.up();
            }
            KeyCode::Down => {
                self.composer.down();
            }
            KeyCode::PageUp => {
                self.scroll += (self.transcript_height as usize).saturating_sub(2).max(1)
            }
            KeyCode::PageDown => {
                self.scroll = self
                    .scroll
                    .saturating_sub((self.transcript_height as usize).saturating_sub(2).max(1))
            }
            KeyCode::Tab => {
                // Complete a slash command.
                let t = self.composer.text();
                if t.starts_with('/') && !t.contains(' ') {
                    let c = self.completions(&t);
                    if c.len() == 1 {
                        self.composer.set_text(&format!("{} ", c[0]));
                    } else if !c.is_empty() {
                        self.state.note(Level::Info, c.join("  "));
                    }
                }
            }
            _ => {}
        }
    }

    fn submit(&mut self, h: &dyn OpSender) {
        if self.composer.is_empty() {
            return;
        }
        let text = self.composer.take();
        self.scroll = 0;
        if let Some(Pending::Ask(q)) = self.state.pending.front().cloned() {
            h.send(Op::AskAnswer {
                request: q.id,
                answer: text,
            });
            self.state.pending.pop_front();
            return;
        }
        // A user command sends its text; a built-in of the same name wins.
        if !slash::is_builtin(&text)
            && let Some(expanded) = commands::expand(&self.commands, &text)
        {
            if self.state.busy {
                self.state.note(
                    Level::Info,
                    "queued: it will be sent when the current turn finishes",
                );
            }
            h.send(Op::UserMessage { text: expanded });
            return;
        }
        match slash::parse(&text) {
            Some(UiCommand::Op(op)) => h.send(op),
            // The terminal shows `/usage` as a text report from the engine.
            Some(UiCommand::Usage(range)) => h.send(Op::Command {
                command: low_types::Command::Usage { range },
            }),
            Some(UiCommand::Help) => self.modal = Some(Modal::Help),
            Some(UiCommand::Quit) => self.exit = Some(TuiExit::Quit),
            Some(UiCommand::ToggleThinking) => {
                self.state.toggle_thinking();
                self.prefs.show_thinking = self.state.show_thinking;
                self.save_prefs();
            }
            Some(UiCommand::SwitchUi) => {
                if self.gui_available {
                    // `/app` hands the session to the app; `/gui` and `/tui` switch views.
                    self.exit = Some(if slash::is_hand_off(&text) {
                        TuiExit::HandOffToApp
                    } else {
                        TuiExit::SwitchToGui
                    });
                } else {
                    self.state.note(
                        Level::Info,
                        "no LOW app was found: install the app, or run `low-app`",
                    );
                }
            }
            Some(UiCommand::Rewind(n)) => {
                if self.state.busy {
                    self.state.note(
                        Level::Warn,
                        "wait for the current turn to finish (or press Esc) before rewinding",
                    );
                } else if let Some((id, text)) = self.state.user_turn_back(n) {
                    h.send(Op::Rewind {
                        to: id,
                        conversation: true,
                        files: true,
                    });
                    self.composer.set_text(&text);
                } else {
                    self.state.note(Level::Info, "nothing to rewind");
                }
            }
            Some(UiCommand::Theme(None)) => {
                let names = low_view::theme::available(&self.themes_dir);
                self.state.note(
                    Level::Info,
                    format!(
                        "themes: {} (current: {})",
                        names.join(", "),
                        self.pal.theme.name
                    ),
                );
            }
            Some(UiCommand::Theme(Some(name))) => {
                match low_view::theme::load(&self.themes_dir, &name) {
                    Ok(t) => {
                        self.prefs.theme = Some(t.name.clone());
                        self.pal.set_theme(t);
                        self.cache.clear();
                        self.save_prefs();
                    }
                    Err(e) => self.state.note(Level::Warn, e),
                }
            }
            Some(UiCommand::Note(n)) => self.state.note(Level::Info, n),
            None => {
                let text = text
                    .strip_prefix('/')
                    .filter(|_| text.starts_with("//"))
                    .map(str::to_string)
                    .unwrap_or(text);
                if self.state.busy {
                    self.state.note(
                        Level::Info,
                        "queued: it will be sent when the current turn finishes",
                    );
                }
                h.send(Op::UserMessage { text });
            }
        }
    }
}
