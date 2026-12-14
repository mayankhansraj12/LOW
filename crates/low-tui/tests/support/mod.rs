//! What the settings area's tests share (plan-tui-settings 6): a fake host that records
//! effects and answers them, a frame of the screen at a size, and the runner of keyboard
//! scripts (`tests/fixtures/ui/tui/keys/*.keys`).

#![allow(dead_code)]

use low_tui::settings::{AppHost, Chrome, Reply, Screen, Target, frame_text};
use low_tui::{KeyCode, KeyEvent, KeyModifiers, Palette};
use low_types::ProjectId;
use low_view::app::settings::{
    Facts, KeyChecked, KeyFrom, KeyRow, Layer, Layers, Loaded, Scope, SettingsEffect,
    SettingsOutcome,
};
use low_view::app::terminal::{Page, SessionFacts};
use low_view::app::{Effect, MemoryFile, Outcome, StoreUsage, TerminalEffect, TerminalOutcome};
use low_view::keymap::{Keymap, Platform};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// LOW's defaults for the keys the pages show, as `Config::default()` gives them.
pub fn defaults() -> Value {
    json!({
        "ui": {"frontend": "tui", "mouse": true, "intro": "once", "theme": "low-dark",
               "show_thinking": false, "reasoning": "notes"},
        "tools": {"web_search": true},
        "attachments": {"image_detail": "auto", "pdf": "auto", "strip_metadata": true,
                        "max_file_mb": 30, "keep_days": 7},
        "usage": {"record": true},
        "context": {"warn_pct": 70, "compact_pct_local": 90, "compact_pct_cloud": 80,
                    "auto_compact": true, "max_read_secs_per_result": 15.0,
                    "cloud_result_cap": 10000, "cloud_max_tokens": 200000},
        "memory": {"files": ["LOW.md", "AGENTS.md"], "budget_local": 2000,
                   "budget_cloud": 8000},
        "cache": {"stable_ttl": "1h", "tail_ttl": "5m"},
        "agent": {"narrate": "on"},
    })
}

/// A host that answers as a real one would, from fixed data, and records every effect.
pub struct FakeHost {
    pub config: Mutex<Value>,
    pub user: Mutex<Value>,
    pub effects: Mutex<Vec<Effect>>,
    /// The next write fails with this reason.
    pub fail: Mutex<Option<String>>,
    /// Why config.toml does not parse, when it does not.
    pub parse_error: Mutex<Option<String>>,
    /// The folder is the project api-server, whose `.low/settings.toml` sets "Compact at,
    /// cloud models" to 75 % ([`FakeHost::in_project`]).
    pub project: Mutex<bool>,
    /// The providers' keys ([`FakeHost::with_keys`]).
    pub keys: Mutex<Vec<KeyRow>>,
}

impl FakeHost {
    /// The settings mockup's state: "Image detail" is Standard, "Compact at, local models"
    /// is 85 %.
    pub fn new() -> Self {
        let mut config = defaults();
        config["attachments"]["image_detail"] = json!("standard");
        config["context"]["compact_pct_local"] = json!(85);
        let user = json!({
            "attachments": {"image_detail": "standard"},
            "context": {"compact_pct_local": 85},
        });
        FakeHost {
            config: Mutex::new(config),
            user: Mutex::new(user),
            effects: Mutex::new(Vec::new()),
            fail: Mutex::new(None),
            parse_error: Mutex::new(None),
            project: Mutex::new(false),
            keys: Mutex::new(Vec::new()),
        }
    }

    /// The wireframes' project: Settings opens in api-server, whose shared file sets
    /// "Compact at, cloud models" to 75 %.
    pub fn in_project(self) -> Self {
        *self.project.lock().unwrap() = true;
        self.config.lock().unwrap()["context"]["compact_pct_cloud"] = json!(75);
        self
    }

    /// The wireframes' keys: Anthropic in credentials.toml and tested, OpenAI with none,
    /// OpenRouter from the environment.
    pub fn with_keys(self) -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        *self.keys.lock().unwrap() = vec![
            KeyRow {
                provider: "anthropic".into(),
                from: KeyFrom::File,
                checked: Some(KeyChecked {
                    at_ms: now - 60_000,
                    ok: true,
                    latency_ms: Some(420),
                }),
            },
            KeyRow {
                provider: "openai".into(),
                from: KeyFrom::Missing,
                checked: None,
            },
            KeyRow {
                provider: "openrouter".into(),
                from: KeyFrom::Env("OPENROUTER_API_KEY".into()),
                checked: None,
            },
        ];
        self
    }

    /// The recorded effects as their `Debug` lines.
    pub fn effect_lines(&self) -> Vec<String> {
        self.effects
            .lock()
            .unwrap()
            .iter()
            .map(|e| format!("{e:?}"))
            .collect()
    }

    fn loaded(&self) -> Loaded {
        Loaded {
            config: self.config.lock().unwrap().clone(),
            theme: "low-dark".into(),
            facts: Facts {
                low_command: Some("/opt/homebrew/bin/low".into()),
                config_file: "/home/ada/.config/low/config.toml".into(),
                version: "0.2.0".into(),
                ..Facts::default()
            },
            layers: Layers {
                defaults: defaults(),
                user: self.user.lock().unwrap().clone(),
                project: if *self.project.lock().unwrap() {
                    vec![Layer {
                        scope: Scope::Project,
                        file: "/work/api-server/.low/settings.toml".into(),
                        values: json!({"context": {"compact_pct_cloud": 75}}),
                        trusted: true,
                        error: None,
                    }]
                } else {
                    Vec::new()
                },
                folder: self
                    .project
                    .lock()
                    .unwrap()
                    .then(|| "/work/api-server".to_string()),
                ..Layers::default()
            },
            error: self.parse_error.lock().unwrap().clone(),
            keys: self.keys.lock().unwrap().clone(),
            ..Loaded::default()
        }
    }
}

fn put(v: &mut Value, key: &str, value: Value) {
    let mut at = v;
    let parts: Vec<&str> = key.split('.').collect();
    for p in &parts[..parts.len() - 1] {
        at = at
            .as_object_mut()
            .unwrap()
            .entry(p.to_string())
            .or_insert_with(|| json!({}));
    }
    at[parts[parts.len() - 1]] = value;
}

impl AppHost for FakeHost {
    fn run(&self, effect: Effect) -> Option<Outcome> {
        self.effects.lock().unwrap().push(effect.clone());
        let fail = || self.fail.lock().unwrap().take();
        Some(match effect {
            Effect::Settings(SettingsEffect::Load) => {
                Outcome::Settings(SettingsOutcome::Loaded(Box::new(self.loaded())))
            }
            Effect::Settings(SettingsEffect::Set { key, value }) => {
                let result = match fail() {
                    Some(e) => Err(e),
                    None => {
                        put(&mut self.config.lock().unwrap(), &key, value.clone());
                        put(&mut self.user.lock().unwrap(), &key, value.clone());
                        Ok(())
                    }
                };
                Outcome::Settings(SettingsOutcome::Saved { key, value, result })
            }
            Effect::Settings(SettingsEffect::Unset(key)) => {
                let value = key
                    .split('.')
                    .try_fold(defaults(), |v, p| v.get(p).cloned())
                    .unwrap_or(Value::Null);
                put(&mut self.config.lock().unwrap(), &key, value.clone());
                Outcome::Settings(SettingsOutcome::Saved {
                    key,
                    value,
                    result: Ok(()),
                })
            }
            Effect::Terminal(TerminalEffect::Storage) => {
                Outcome::Terminal(TerminalOutcome::Storage(Ok(StoreUsage {
                    files: 37,
                    bytes: 214_000_000,
                    unused_files: 12,
                    unused_bytes: 38_000_000,
                })))
            }
            Effect::Terminal(TerminalEffect::MemoryFiles(_)) => {
                Outcome::Terminal(TerminalOutcome::MemoryFiles(vec![
                    MemoryFile {
                        path: "~/.config/low/LOW.md".into(),
                        tokens: Some(212),
                    },
                    MemoryFile {
                        path: "LOW.md".into(),
                        tokens: Some(1400),
                    },
                    MemoryFile {
                        path: "LOW.local.md".into(),
                        tokens: None,
                    },
                ]))
            }
            Effect::Terminal(TerminalEffect::Acks) => Outcome::Terminal(TerminalOutcome::Acks(0)),
            _ => return None,
        })
    }

    fn project(&self) -> Option<ProjectId> {
        None
    }
}

/// A screen open on `page` against `host`, with no variables set and a session in ask mode.
pub fn screen(host: &FakeHost, page: Page) -> Screen {
    // The wireframes' chords, on every system: Ctrl, not Command.
    let keymap = Keymap::new(Platform::Other);
    let session = SessionFacts {
        title: "Fix flaky parser test".into(),
        model: "anthropic/claude-opus-5-5".into(),
        ..SessionFacts::default()
    };
    let mut s = Screen::new(keymap, Some(session));
    s.set_env(Default::default());
    // The frames are the same on every system: a Mac's rows.
    s.set_os(low_view::app::settings::Os::Mac);
    s.set_cwd(Some(PathBuf::from("/work/api")));
    s.open(Target::Page(page), host);
    s
}

pub fn chrome() -> Chrome {
    Chrome {
        session: true,
        ..Chrome::default()
    }
}

pub fn palette() -> Palette {
    Palette::new(low_view::theme::low_dark())
}

/// The screen drawn at `w` × `h`, as text.
pub fn frame(s: &mut Screen, w: u16, h: u16) -> String {
    frame_text(s, w, h, &palette(), &chrome())
}

/// The fixtures' folder.
pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ui/tui")
}

/// Compare `want` with a fixture file, writing it with `LOW_BLESS=1`.
pub fn check(path: &Path, want: &str) {
    if std::env::var_os("LOW_BLESS").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, want).unwrap();
    }
    let have = std::fs::read_to_string(path).unwrap_or_default();
    assert!(
        have == want,
        "{} differs; run LOW_BLESS=1 cargo test -p low-tui --test settings_frames\n{want}",
        path.display()
    );
}

/// A key as a script names it: `down`, `enter`, `esc`, `ctrl+c`, `f5`, or one character.
pub fn key(name: &str) -> KeyEvent {
    let (mods, name) = match name.strip_prefix("ctrl+") {
        Some(rest) => (KeyModifiers::CONTROL, rest),
        None => (KeyModifiers::NONE, name),
    };
    let code = match name {
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "enter" => KeyCode::Enter,
        "esc" => KeyCode::Esc,
        "tab" => KeyCode::Tab,
        "space" => KeyCode::Char(' '),
        "backspace" => KeyCode::Backspace,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pgup" => KeyCode::PageUp,
        "pgdn" => KeyCode::PageDown,
        f if f.starts_with('f') && f.len() > 1 => KeyCode::F(f[1..].parse().unwrap()),
        c if c.chars().count() == 1 => KeyCode::Char(c.chars().next().unwrap()),
        other => panic!("no key {other}"),
    };
    KeyEvent::new(code, mods)
}

/// Run a keyboard script against a screen on `host`. A line is `page SLUG`, `key NAME`,
/// `type TEXT`, `fail REASON` (the next write fails), `expect "TEXT"` (the 80 × 24 frame
/// shows it), `absent "TEXT"`, `effect WORDS…` (some recorded effect has every word),
/// `reply WORDS` (the last key's reply), or `paste TEXT`. Blank lines and `#` lines are for people.
pub fn run_script(script: &str, host: &FakeHost) {
    let mut s = screen(host, Page::default());
    let mut last = Reply::Stay;
    for (n, line) in script.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = format!("line {}: {line}", n + 1);
        let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
        let quoted = || rest.trim().trim_matches('"').to_string();
        match verb {
            "page" => {
                let p = Page::find(rest).unwrap_or_else(|| panic!("{at}: no page"));
                s.open(Target::Page(p), host);
            }
            "key" => last = s.on_key(key(rest.trim()), host),
            "type" => {
                for c in rest.chars() {
                    last = s.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE), host);
                }
            }
            "fail" => *host.fail.lock().unwrap() = Some(rest.trim().to_string()),
            "paste" => s.on_paste(rest),
            "expect" => {
                let f = frame(&mut s, 80, 24);
                assert!(f.contains(&quoted()), "{at}\n{f}");
            }
            "absent" => {
                let f = frame(&mut s, 80, 24);
                assert!(!f.contains(&quoted()), "{at}\n{f}");
            }
            "effect" => {
                let lines = host.effect_lines();
                assert!(
                    lines
                        .iter()
                        .any(|l| rest.split_whitespace().all(|w| l.contains(w))),
                    "{at}\n{lines:#?}"
                );
            }
            "reply" => {
                let r = format!("{last:?}");
                assert!(rest.split_whitespace().all(|w| r.contains(w)), "{at}: {r}");
            }
            other => panic!("{at}: no verb {other}"),
        }
    }
}
