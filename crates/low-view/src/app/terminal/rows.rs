//! The rows the terminal round added (plan-tui-settings 1.5), and what every stored row
//! shows and does: its value in words, who set it, its inspector and its keys. A page
//! module makes its own items and hands the rows of its layout to [`row_items`],
//! [`row_detail`] and [`row_input`].

use super::{Ask, Confirm, Detail, Editor, Group, Item, Kind, Marks, Source, Step, TerminalState};
use crate::app::model::AppModel;
use crate::app::settings::{
    self, Applies, BOOL, Choice, Control, Row, Scope, Section as S, SettingsAction, Store, V,
    applies, apps_only, c, in_group, lookup, project_may_set, row, with_default, with_detail,
};
use crate::words;
use serde_json::Value;

const fn terminal_only(mut r: Row) -> Row {
    r.shows = settings::Shows::Terminal;
    r
}

const fn number(unit: &'static str, min: i64, max: i64) -> Control {
    Control::Number { unit, min, max }
}

/// The rows the terminal round added for keys no interface had a control for, in the
/// order of the terminal's pages. Their help and choices are the terminal's new words
/// (4.4). Since owner decision Q2 the apps draw them too (`Shows::All`, and `app.editor`
/// as an app row); `ui.frontend`, `ui.mouse`, `ui.intro` and `ui.bell` stay the
/// terminal's own (`Shows::Terminal`). The rows of `[shell]`, `[rewind]` and the
/// allowlist's lists (plan-windows-shell) joined them. They stay out of `settings::ROWS`,
/// so settings-rows.json does not list them.
pub static ROWS_TERMINAL: &[Row] = &[
    // General › This terminal
    terminal_only(applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "ui.frontend",
                        S::General,
                        "Plain low opens",
                        Control::Segmented(&[
                            c(V::Str("tui"), words::TERMINAL_INTERFACE),
                            c(V::Str("gui"), words::LOW_APP),
                        ]),
                        Store::Config("ui.frontend"),
                    ),
                    "What low with no command starts. low tui and low app always open their \
                     own.",
                ),
                V::Str("tui"),
            ),
            words::THIS_TERMINAL,
        ),
        Applies::Restart,
    )),
    terminal_only(applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "ui.mouse",
                        S::General,
                        "The wheel scrolls the chat",
                        BOOL,
                        Store::Config("ui.mouse"),
                    ),
                    "Off: the terminal selects text, and PgUp and PgDn scroll the chat. \
                     /mouse switches it for one run.",
                ),
                V::Bool(true),
            ),
            words::THIS_TERMINAL,
        ),
        Applies::Now,
    )),
    terminal_only(applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "ui.intro",
                        S::General,
                        "Launch animation",
                        Control::Segmented(&[
                            c(V::Str("once"), "Once"),
                            c(V::Str("always"), "Every launch"),
                            c(V::Str("never"), "Never"),
                        ]),
                        Store::Config("ui.intro"),
                    ),
                    "The mark assembles when low starts: every time, once for each LOW \
                     version, or never.",
                ),
                V::Str("always"),
            ),
            words::THIS_TERMINAL,
        ),
        Applies::Restart,
    )),
    // The bell (plan-windows-shell 2.6): the terminal's own, as only a terminal rings.
    terminal_only(applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "ui.bell",
                        S::General,
                        words::BELL_ROW,
                        Control::Segmented(&[
                            c(V::Str("unfocused"), "When not in front"),
                            c(V::Str("always"), "Always"),
                            c(V::Str("notify"), "Notification"),
                            c(V::Str("off"), "Off"),
                        ]),
                        Store::Config("ui.bell"),
                    ),
                    "When a turn that took over 5 s ends, or an approval or a question \
                     waits. Notification sends a desktop notification through the terminal \
                     instead of the bell. The terminal only: the apps notify on their own.",
                ),
                V::Str("unfocused"),
            ),
            words::THIS_TERMINAL,
        ),
        Applies::Now,
    )),
    // General › Attached files
    applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "attachments.max_file_mb",
                        S::General,
                        "Largest file",
                        number("MB", 1, 1024),
                        Store::Config("attachments.max_file_mb"),
                    ),
                    "The largest file LOW attaches.",
                ),
                V::Int(30),
            ),
            settings::ATTACHED_FILES,
        ),
        Applies::Restart,
    ),
    applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "attachments.keep_days",
                        S::General,
                        "Remove unused files after",
                        number("days", 0, 3650),
                        Store::Config("attachments.keep_days"),
                    ),
                    "Files no chat uses are removed after this long, once a day while LOW is idle.",
                ),
                V::Int(7),
            ),
            settings::ATTACHED_FILES,
        ),
        Applies::Restart,
    ),
    // General › Usage history
    applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "usage.record",
                        S::General,
                        "Keep the usage history",
                        BOOL,
                        Store::Config("usage.record"),
                    ),
                    "Every request's tokens and cost, kept on this computer. Off: the history \
                     stops; each session's own log still keeps its requests.",
                ),
                V::Bool(true),
            ),
            words::USAGE_HISTORY,
        ),
        Applies::Now,
    ),
    // Providers › Where keys are kept
    applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "secrets.store",
                        S::Providers,
                        "Keep keys and sign-ins in",
                        Control::Segmented(&[
                            c(V::Str("keychain"), words::SYSTEM_KEYCHAIN),
                            c(V::Str("file"), words::PRIVATE_FILE),
                        ]),
                        Store::Config("secrets.store"),
                    ),
                    "The keychain may ask for your password. The file is credentials.toml in \
                     LOW's config folder, readable only by you.",
                ),
                V::Str("keychain"),
            ),
            words::WHERE_KEYS,
        ),
        Applies::Restart,
    ),
    // Local models
    applies(
        with_default(
            with_detail(
                row(
                    "local.idle_minutes",
                    S::LocalModels,
                    "Stop an idle model after",
                    number("min", 0, 1440),
                    Store::Config("local.idle_minutes"),
                ),
                "A model LOW started stops after this long without a turn.",
            ),
            V::Int(15),
        ),
        Applies::NextLoad,
    ),
    // MCP servers › Limits
    applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "mcp.max_tools_full",
                        S::Mcp,
                        "Most tools offered to cloud models",
                        number("", 0, 500),
                        Store::Config("mcp.max_tools_full"),
                    ),
                    "Tools beyond the limit are left out, and each server's block says how \
                     many are offered.",
                ),
                V::Int(40),
            ),
            words::LIMITS,
        ),
        Applies::NewSessions,
    ),
    applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "mcp.max_tokens_full",
                        S::Mcp,
                        "Most tokens for their descriptions, cloud models",
                        number("tokens", 0, u32::MAX as i64),
                        Store::Config("mcp.max_tokens_full"),
                    ),
                    "What the tools' descriptions may add to every prompt.",
                ),
                V::Int(6000),
            ),
            words::LIMITS,
        ),
        Applies::NewSessions,
    ),
    applies(
        in_group(
            with_default(
                row(
                    "mcp.max_tools_lean",
                    S::Mcp,
                    "Most tools offered to local models",
                    number("", 0, 500),
                    Store::Config("mcp.max_tools_lean"),
                ),
                V::Int(8),
            ),
            words::LIMITS,
        ),
        Applies::NewSessions,
    ),
    applies(
        in_group(
            with_default(
                row(
                    "mcp.max_tokens_lean",
                    S::Mcp,
                    "Most tokens for their descriptions, local models",
                    number("tokens", 0, u32::MAX as i64),
                    Store::Config("mcp.max_tokens_lean"),
                ),
                V::Int(1000),
            ),
            words::LIMITS,
        ),
        Applies::NewSessions,
    ),
    applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "mcp.idle_minutes",
                        S::Mcp,
                        "Stop an idle server after",
                        number("min", 1, 1440),
                        Store::Config("mcp.idle_minutes"),
                    ),
                    "A server with no call for this long is stopped; the next call starts it \
                     again.",
                ),
                V::Int(10),
            ),
            words::LIMITS,
        ),
        Applies::NewSessions,
    ),
    // Advanced › Sub-agents
    applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "agents.enabled",
                        S::Advanced,
                        "Let the model start sub-agents",
                        BOOL,
                        Store::Config("agents.enabled"),
                    ),
                    "The task tool runs a read-only sub-agent with limits of its own.",
                ),
                V::Bool(true),
            ),
            words::SUB_AGENTS,
        ),
        Applies::NextContext,
    ),
    applies(
        in_group(
            with_detail(
                row(
                    "agents.local",
                    S::Advanced,
                    "Also for local models",
                    BOOL,
                    Store::Config("agents.local"),
                ),
                "Off, because a sub-agent would push the conversation out of a local server's \
                 cache.",
            ),
            words::SUB_AGENTS,
        ),
        Applies::NextContext,
    ),
    applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "agents.parallel",
                        S::Advanced,
                        "Run at once",
                        number("", 1, 24),
                        Store::Config("agents.parallel"),
                    ),
                    "How many sub-agents work at the same time on a cloud model, 1 to 24. LOW \
                     slows down when the provider limits requests.",
                ),
                V::Int(8),
            ),
            words::SUB_AGENTS,
        ),
        Applies::Now,
    ),
    applies(
        in_group(
            with_default(
                row(
                    "agents.max_steps",
                    S::Advanced,
                    "Most steps",
                    number("", 1, 500),
                    Store::Config("agents.max_steps"),
                ),
                V::Int(40),
            ),
            words::SUB_AGENTS,
        ),
        Applies::Now,
    ),
    applies(
        in_group(
            with_default(
                row(
                    "agents.timeout_secs",
                    S::Advanced,
                    "Time limit",
                    number("s", 10, 86_400),
                    Store::Config("agents.timeout_secs"),
                ),
                V::Int(900),
            ),
            words::SUB_AGENTS,
        ),
        Applies::Now,
    ),
    applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "agents.max_tokens",
                        S::Advanced,
                        "Most input tokens",
                        number("tokens", 0, u32::MAX as i64),
                        Store::Config("agents.max_tokens"),
                    ),
                    "Over the sub-agent's whole run.",
                ),
                V::Int(300_000),
            ),
            words::SUB_AGENTS,
        ),
        Applies::Now,
    ),
    applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "agents.turn_max_tokens",
                        S::Advanced,
                        "Most input tokens per turn",
                        number("tokens", 0, u32::MAX as i64),
                        Store::Config("agents.turn_max_tokens"),
                    ),
                    "Over all the sub-agents one message starts.",
                ),
                V::Int(3_000_000),
            ),
            words::SUB_AGENTS,
        ),
        Applies::Now,
    ),
    applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "agents.turn_timeout_secs",
                        S::Advanced,
                        "Time limit per turn",
                        number("s", 0, 86_400),
                        Store::Config("agents.turn_timeout_secs"),
                    ),
                    "For all the sub-agents one message starts. Time spent waiting for you is not \
                     counted.",
                ),
                V::Int(1800),
            ),
            words::SUB_AGENTS,
        ),
        Applies::Now,
    ),
    applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "agents.turn_max_cost_usd",
                        S::Advanced,
                        "Most cost per turn",
                        number("$", 0, 1000),
                        Store::Config("agents.turn_max_cost_usd"),
                    ),
                    "For all the sub-agents one message starts, on a model paid per token.",
                ),
                V::Int(0),
            ),
            words::SUB_AGENTS,
        ),
        Applies::Now,
    ),
    applies(
        in_group(
            with_detail(
                row(
                    "agents.tools",
                    S::Advanced,
                    "Tools",
                    Control::Names,
                    Store::Config("agents.tools"),
                ),
                "The built-in tools a sub-agent gets.",
            ),
            words::SUB_AGENTS,
        ),
        Applies::Now,
    ),
    // Permissions › Sandbox: the allowlist's domains (plan-windows-shell 2.5). The pages
    // draw the sets as a switch each (`settings::ALLOW_SETS`).
    in_group(
        with_detail(
            row(
                "sandbox.allow_sets",
                S::Permissions,
                words::ALLOW_SETS_ROW,
                Control::Names,
                Store::Config("sandbox.allow_sets"),
            ),
            "With the Allowlist: LOW's sets of domains for package registries, all off \
             until you choose. Each domain covers its subdomains.",
        ),
        "Sandbox",
    ),
    in_group(
        with_detail(
            row(
                "sandbox.allow_domains",
                S::Permissions,
                words::OTHER_DOMAINS_ROW,
                Control::Names,
                Store::Config("sandbox.allow_domains"),
            ),
            "With the Allowlist: more domains commands may reach, such as \
             internal.example.com or 10.1.2.3:8443. Each covers its subdomains; an address \
             needs its own entry.",
        ),
        "Sandbox",
    ),
    // Advanced › Commands (plan-windows-shell 2.1 and 2.3).
    applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "shell.timeout_secs",
                        S::Advanced,
                        words::COMMAND_TIME_LIMIT,
                        number("s", 1, 3600),
                        Store::Config("shell.timeout_secs"),
                    ),
                    "How long a command may run when the model sets no limit. Anything \
                     longer belongs in the background.",
                ),
                V::Int(120),
            ),
            words::COMMANDS_GROUP,
        ),
        Applies::Now,
    ),
    applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "shell.max_timeout_secs",
                        S::Advanced,
                        words::COMMAND_LONGEST,
                        number("s", 1, 3600),
                        Store::Config("shell.max_timeout_secs"),
                    ),
                    "The most a command may ask for, up to an hour.",
                ),
                V::Int(600),
            ),
            words::COMMANDS_GROUP,
        ),
        Applies::Now,
    ),
    applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "shell.background_max",
                        S::Advanced,
                        words::BACKGROUND_MAX_ROW,
                        number("", 1, 64),
                        Store::Config("shell.background_max"),
                    ),
                    "The most that run at once in a session; another is refused until one \
                     stops.",
                ),
                V::Int(8),
            ),
            words::COMMANDS_GROUP,
        ),
        Applies::Now,
    ),
    applies(
        in_group(
            with_default(
                with_detail(
                    row(
                        "shell.windows",
                        S::Advanced,
                        words::SHELL_WINDOWS_ROW,
                        Control::Picker(&[
                            c(V::Str("auto"), words::AUTOMATIC),
                            c(V::Str("git-bash"), "Git Bash"),
                            c(V::Str("pwsh"), "PowerShell 7"),
                            c(V::Str("powershell"), "Windows PowerShell 5.1"),
                            c(V::Str("cmd"), "cmd"),
                        ]),
                        Store::Config("shell.windows"),
                    ),
                    "Automatic takes Git Bash, then PowerShell 7, then Windows PowerShell \
                     5.1; cmd only when chosen. It applies to new conversations, and to an \
                     open one from its next context.",
                ),
                V::Str("auto"),
            ),
            words::COMMANDS_GROUP,
        ),
        Applies::NextContext,
    ),
    applies(
        in_group(
            with_detail(
                row(
                    "shell.path",
                    S::Advanced,
                    words::SHELL_PATH_ROW,
                    Control::Text {
                        placeholder: "Found by LOW",
                    },
                    Store::Config("shell.path"),
                ),
                "Only when LOW cannot find the chosen shell: its program, such as \
                 C:\\Program Files\\Git\\bin\\bash.exe.",
            ),
            words::COMMANDS_GROUP,
        ),
        Applies::NextContext,
    ),
    // Advanced › Rewind (plan-windows-shell 2.4); the bounds are config.toml's own.
    in_group(
        with_default(
            with_detail(
                row(
                    "rewind.commands",
                    S::Advanced,
                    words::REWIND_COMMANDS_ROW,
                    BOOL,
                    Store::Config("rewind.commands"),
                ),
                "Rewind and Review also undo what commands change in the project. Your own \
                 ! commands, background commands and changes outside the project are never \
                 tracked.",
            ),
            V::Bool(true),
        ),
        words::REWIND_GROUP,
    ),
    // Desktop app › Review
    apps_only(in_group(
        with_detail(
            row(
                "app.editor",
                S::Advanced,
                "Open files with",
                Control::Text {
                    placeholder: words::EDITOR_PLACEHOLDER,
                },
                Store::Config("app.editor"),
            ),
            "The command the Review tab runs to open a file at a line: code -g {path}:{line}. \
             Empty: the system's default application.",
        ),
        words::REVIEW,
    )),
];

/// A number with its unit, or the word its zero means: "70 %", "15 s", "Never".
pub fn number_words(row: &Row, n: f64) -> String {
    if n == 0.0 {
        let zero = match row.id {
            "local.idle_minutes" => Some(words::NEVER),
            "agents.max_tokens"
            | "agents.turn_max_tokens"
            | "agents.turn_timeout_secs"
            | "agents.turn_max_cost_usd" => Some(words::NO_LIMIT),
            "mcp.max_tools_lean" => Some(words::NONE),
            "attachments.keep_days" => Some(words::ONLY_WHEN_CLEANING),
            _ => None,
        };
        if let Some(z) = zero {
            return z.to_string();
        }
    }
    let unit = match row.control {
        Control::Number { unit, .. } => unit,
        _ => "",
    };
    let num = if n.fract() == 0.0 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    };
    match unit {
        "" => num,
        "$" if n.fract() != 0.0 => format!("${n:.2}"),
        "$" => format!("${num}"),
        "days" if n == 1.0 => "1 day".into(),
        u => format!("{num} {u}"),
    }
}

/// A JSON value in a row's words: "on", a choice's label, a number with its unit.
pub(crate) fn words_of(row: &Row, v: Option<&Value>) -> String {
    let v = v.filter(|v| !v.is_null());
    match row.control {
        Control::Toggle { on, .. } => {
            if v.is_some_and(|v| *v == on.json()) {
                "on".into()
            } else {
                "off".into()
            }
        }
        Control::Segmented(cs) | Control::Picker(cs) | Control::RadioCards(cs) => choice_of(cs, v)
            .map_or_else(
                || v.map(plain).unwrap_or_default(),
                |i| cs[i].label.to_string(),
            ),
        Control::Number { .. } => v
            .and_then(Value::as_f64)
            .map(|n| number_words(row, n))
            .unwrap_or_default(),
        Control::Port => match v.and_then(Value::as_i64) {
            Some(p) => format!("Fixed · {p}"),
            None => words::AUTOMATIC.into(),
        },
        Control::Themes | Control::ThemePicker | Control::Models | Control::Path => {
            v.map(plain).unwrap_or_else(|| words::NONE.into())
        }
        Control::Text { placeholder } => v.map(plain).unwrap_or_else(|| placeholder.into()),
        Control::Rules | Control::Folders | Control::Names => {
            let n = v.and_then(Value::as_array).map_or(0, Vec::len);
            n.to_string()
        }
        Control::Fact | Control::Actions => String::new(),
    }
}

fn plain(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The index of the choice `v` is (`None` matches a choice of [`V::Null`]).
fn choice_of(cs: &[Choice], v: Option<&Value>) -> Option<usize> {
    let v = v.cloned().unwrap_or(Value::Null);
    cs.iter().position(|c| c.value.json() == v)
}

/// LOW's default for a row's key: `Config::default()` as the layers carry it, else the
/// row's own, else off or empty.
pub(crate) fn default_of(m: &AppModel, row: &Row) -> Option<Value> {
    if let Some(key) = row.key()
        && let Some(v) = lookup(&m.settings.layers.defaults, key)
    {
        return Some(v.clone());
    }
    match row.store {
        Store::PrefsTheme => return lookup(&m.settings.config, "ui.theme").cloned(),
        Store::PrefsShowThinking => {
            return lookup(&m.settings.config, "ui.show_thinking").cloned();
        }
        _ => {}
    }
    match (row.default, row.control) {
        (Some(v), _) => Some(v.json()).filter(|v| !v.is_null()),
        (None, Control::Toggle { off, .. }) => Some(off.json()).filter(|v| !v.is_null()),
        _ => None,
    }
}

/// What a row shows: the value, and who set it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shown {
    /// The value in effect in this folder (in a project's scope: that file's own).
    pub value: Option<Value>,
    pub source: Source,
    /// Your own value, when a project's file wins over it.
    pub yours: Option<Value>,
    pub default: Option<Value>,
}

/// The value a row shows in the scope on screen.
pub(crate) fn shown(m: &AppModel, row: &Row) -> Shown {
    let s = &m.settings;
    let default = default_of(m, row);
    let (value, source) = match row.store {
        Store::PrefsTheme => (Some(Value::String(s.theme.clone())), Source::Prefs),
        Store::PrefsShowThinking => (Some(Value::Bool(s.show_thinking)), Source::Prefs),
        Store::Config(key) => {
            if s.scope == Scope::ProjectLocal {
                let own = s
                    .layers
                    .layer(Scope::ProjectLocal)
                    .and_then(|l| lookup(&l.values, key).cloned());
                let source = if own.is_some() {
                    Source::ProjectLocal
                } else {
                    Source::Default
                };
                return Shown {
                    yours: s.value(key).cloned(),
                    value: own,
                    source,
                    default,
                };
            }
            let layer = s
                .layers
                .project
                .iter()
                .rev()
                .filter(|l| l.trusted)
                .find_map(|l| lookup(&l.values, key).map(|v| (l.scope, v.clone())));
            let mine = s.value(key).cloned().or_else(|| default.clone());
            if let Some((scope, v)) = layer {
                let source = match scope {
                    Scope::ProjectLocal => Source::ProjectLocal,
                    _ => Source::Project,
                };
                return Shown {
                    value: Some(v),
                    source,
                    yours: mine,
                    default,
                };
            }
            let source = if let Some(f) = s.layers.flag(key) {
                Source::Flag(f.to_string())
            } else if lookup(&s.layers.user, key).is_some() || differs(&mine, &default) {
                Source::User
            } else {
                Source::Default
            };
            (mine, source)
        }
        Store::None | Store::Unavailable(_) => (None, Source::Default),
    };
    Shown {
        value,
        source,
        yours: None,
        default,
    }
}

/// Two values differ, a missing one being the same as null.
fn differs(a: &Option<Value>, b: &Option<Value>) -> bool {
    let n = |v: &Option<Value>| v.clone().filter(|v| !v.is_null());
    n(a) != n(b)
}

/// The file in scope (its full path), and its name for the inspector.
pub fn scope_file(m: &AppModel) -> (String, &'static str) {
    let s = &m.settings;
    match s.scope {
        Scope::User | Scope::Project => (s.facts.config_file.clone(), "config.toml"),
        Scope::ProjectLocal => (local_file(m), ".low/settings.local.toml"),
    }
}

fn local_file(m: &AppModel) -> String {
    let s = &m.settings;
    s.layers
        .layer(Scope::ProjectLocal)
        .map(|l| l.file.clone())
        .or_else(|| {
            s.layers
                .folder
                .as_ref()
                .map(|f| format!("{f}/.low/settings.local.toml"))
        })
        .unwrap_or_default()
}

/// "[context] compact_pct_cloud", or a top-level key as it is.
pub(crate) fn key_words(key: &str) -> String {
    match key.rsplit_once('.') {
        Some((table, k)) => format!("[{table}] {k}"),
        None => key.to_string(),
    }
}

/// Why a row cannot be changed here, when it cannot.
pub(crate) fn disabled(m: &AppModel, row: &Row) -> Option<String> {
    let s = &m.settings;
    if let Some(r) = settings::unavailable_reason(row) {
        return Some(r);
    }
    let key = row.key()?;
    if s.parse_error.is_some() && s.scope == Scope::User {
        return Some(words::UNTIL_IT_READS.into());
    }
    if s.scope == Scope::ProjectLocal && !project_may_set(key) {
        return Some(words::YOUR_SETTINGS_ONLY.into());
    }
    if let Some(flag) = s.layers.flag(key) {
        let why = words::fill(words::FLAG_WINS, &[("flag", flag)]);
        return Some(words::fill(words::NOT_AVAILABLE, &[("reason", &why)]));
    }
    None
}

/// The items of a stored row: one line, or for a list its entries and "+ Add…", or for
/// radio cards a line a choice.
pub fn row_items(m: &AppModel, _t: &TerminalState, row: &Row) -> Vec<Item> {
    let s = &m.settings;
    let sh = shown(m, row);
    let changed = match row.store {
        Store::Config(_) | Store::PrefsTheme | Store::PrefsShowThinking => {
            differs(&sh.value, &sh.default)
        }
        _ => false,
    };
    let key = row.key().unwrap_or(row.id);
    let marks = Marks {
        changed,
        pending: s.pending() > 0 && pending_key(m, key),
        failed: s.row_errors.contains_key(key),
        source: sh.source.clone(),
    };
    let tag = sh.source.tag(s.scope);
    let disabled = disabled(m, row);
    let mut value = words_of(row, sh.value.as_ref());
    if s.scope == Scope::ProjectLocal && sh.value.is_none() && row.key().is_some() {
        let yours = words_of(row, sh.yours.as_ref().or(sh.default.as_ref()));
        value = words::fill(words::NOT_SET_YOURS, &[("value", &yours)]);
    }
    let base = Item {
        id: row.id.to_string(),
        label: row.label.to_string(),
        value,
        tag,
        marks,
        disabled,
        ..Item::default()
    };
    let base = Item {
        lines: extra_lines(m, row),
        ..base
    };
    match row.control {
        Control::Toggle { on, .. } => vec![Item {
            kind: Kind::Toggle(sh.value.as_ref() == Some(&on.json())),
            ..base
        }],
        Control::Segmented(_)
        | Control::Picker(_)
        | Control::Port
        | Control::Themes
        | Control::ThemePicker
        | Control::Models => vec![Item {
            kind: Kind::Choice,
            ..base
        }],
        Control::RadioCards(cs) => {
            let at = choice_of(cs, sh.value.as_ref());
            cs.iter()
                .enumerate()
                .map(|(i, c)| Item {
                    id: format!("{}#{i}", row.id),
                    kind: Kind::Radio(at == Some(i)),
                    label: c.label.to_string(),
                    value: String::new(),
                    lines: c.detail.map(str::to_string).into_iter().collect(),
                    marks: Marks {
                        changed: at == Some(i) && base.marks.changed,
                        ..base.marks.clone()
                    },
                    ..base.clone()
                })
                .collect()
        }
        Control::Number { .. } => vec![Item {
            kind: Kind::Number,
            ..base
        }],
        Control::Text { .. } => vec![Item {
            kind: Kind::TextValue,
            ..base
        }],
        Control::Path => vec![Item {
            kind: Kind::Path,
            ..base
        }],
        Control::Rules | Control::Folders | Control::Names => {
            let entries: Vec<String> = sh
                .value
                .as_ref()
                .and_then(Value::as_array)
                .map(|a| a.iter().map(plain).collect())
                .unwrap_or_default();
            let mut out: Vec<Item> = entries
                .into_iter()
                .map(|e| Item {
                    id: format!("{}#{e}", row.id),
                    kind: Kind::Entry,
                    depth: 1,
                    label: e,
                    disabled: base.disabled.clone(),
                    ..Item::default()
                })
                .collect();
            out.push(Item {
                id: format!("{}#+", row.id),
                kind: Kind::AddEntry,
                depth: 1,
                label: add_label(row).to_string(),
                disabled: base.disabled.clone(),
                ..Item::default()
            });
            out
        }
        Control::Fact => vec![Item {
            kind: Kind::Fact,
            ..base
        }],
        Control::Actions => vec![Item {
            kind: Kind::Button,
            ..base
        }],
    }
}

/// Lines a row shows under it that come from the configuration: `[rewind]`'s bounds.
fn extra_lines(m: &AppModel, row: &Row) -> Vec<String> {
    match row.id {
        "rewind.commands" => vec![m.settings.rewind_bounds()],
        _ => Vec::new(),
    }
}

fn pending_key(m: &AppModel, key: &str) -> bool {
    m.settings.pending_on(key)
}

/// "+ Add a rule…" and its kin, without the `+`.
fn add_label(row: &Row) -> &'static str {
    match row.control {
        Control::Rules => "Add a rule…",
        Control::Folders => words::ADD_FOLDER,
        _ => match row.id {
            "memory.files" => "Add a file name…",
            "sandbox.allow_domains" => "Add a domain…",
            "agents.tools" => "Add a tool…",
            _ => "Add…",
        },
    }
}

/// The items of a page: each group's heading, then its slots. `own` makes the items of a
/// slot the page draws itself (a `+` slot, or a row it draws its own way); every other
/// slot is a row ([`row_items`]).
pub(crate) fn page(
    m: &AppModel,
    t: &TerminalState,
    groups: &[Group],
    own: impl Fn(&str) -> Option<Vec<Item>>,
) -> Vec<Item> {
    let mut out = Vec::new();
    for g in groups {
        if let Some(h) = g.heading {
            out.push(Item {
                id: format!("#{h}"),
                kind: Kind::Heading,
                label: h.to_string(),
                ..Item::default()
            });
        }
        for slot in g.slots {
            if let Some(items) = own(slot) {
                out.extend(items);
            } else if let Some(r) = super::row(slot)
                && settings::shown_on(r, t.os)
            {
                out.extend(row_items(m, t, r));
            }
        }
    }
    out
}

/// Help the terminal adds to a row of the apps' table (what the engine does with it).
fn terminal_help(id: &str) -> Option<&'static str> {
    match id {
        "permissions.add_dirs" => Some(
            "A change applies at once to the rules; the OS sandbox's writable folders stay as \
             they were when the session opened.",
        ),
        _ => None,
    }
}

/// The inspector of a stored row.
pub(crate) fn row_detail(m: &AppModel, row: &Row, item: &Item) -> Detail {
    let s = &m.settings;
    let sh = shown(m, row);
    let mut facts = Vec::new();
    let mut notes = Vec::new();
    if let Some(key) = row.key().or(match row.store {
        Store::PrefsTheme => Some("theme"),
        Store::PrefsShowThinking => Some("show_thinking"),
        _ => None,
    }) {
        facts.push((words::VALUE.to_string(), item.value.clone()));
        let default = words_of(row, sh.default.as_ref());
        facts.push((
            words::DEFAULT.to_string(),
            if default.is_empty() {
                words::NONE.into()
            } else {
                default
            },
        ));
        match row.control {
            Control::Number { min, max, .. } => {
                let range = if max >= u32::MAX as i64 {
                    words::fill(words::AND_UP, &[("n", &min.to_string())])
                } else {
                    words::fill(
                        words::FROM_TO,
                        &[("n", &min.to_string()), ("m", &max.to_string())],
                    )
                };
                facts.push((words::RANGE.into(), range));
            }
            Control::Segmented(cs) | Control::Picker(cs) | Control::RadioCards(cs) => {
                let labels: Vec<&str> = cs.iter().map(|c| c.label).collect();
                facts.push((words::CHOICES.into(), labels.join(" · ")));
            }
            _ => {}
        }
        let (file, key_line) = match (&sh.source, row.store) {
            (_, Store::PrefsTheme | Store::PrefsShowThinking) => ("ui.toml", key.to_string()),
            (Source::Project, _) => (".low/settings.toml", key_words(key)),
            (Source::ProjectLocal, _) => (".low/settings.local.toml", key_words(key)),
            _ => (scope_file(m).1, key_words(key)),
        };
        let in_scope = match (&sh.source, s.scope) {
            (Source::Project, _) => false,
            (Source::ProjectLocal, scope) => scope == Scope::ProjectLocal,
            (Source::Flag(_) | Source::Env(_), _) => false,
            _ => true,
        };
        if in_scope {
            facts.push((words::STORED_IN.into(), file.into()));
            facts.push((String::new(), key_line));
        } else {
            let by = match &sh.source {
                Source::Flag(f) | Source::Env(f) => f.clone(),
                Source::Project => words::THIS_PROJECT.into(),
                Source::ProjectLocal => words::SCOPE_LOCAL.into(),
                _ => words::SCOPE_USER.into(),
            };
            facts.push((words::SET_BY.into(), by));
            facts.push((String::new(), file.into()));
            facts.push((String::new(), key_line));
        }
        if matches!(sh.source, Source::Project | Source::ProjectLocal) && s.scope == Scope::User {
            let yours = words_of(row, sh.yours.as_ref());
            facts.push((words::YOURS.into(), format!("{yours}  (config.toml)")));
            notes.push(words::PROJECT_WINS.into());
        }
        facts.push((words::APPLIES.into(), row.applies.words().into()));
        if item.marks.changed {
            notes.insert(0, format!("● {} · {}", words::CHANGED, words::R_RESETS));
        }
    }
    if let Some(d) = &item.disabled {
        notes.push(d.clone());
    }
    let help = match (row.detail, terminal_help(row.id)) {
        (Some(d), Some(more)) => format!("{d} {more}"),
        (Some(d), None) => d.to_string(),
        (None, more) => more.unwrap_or_default().to_string(),
    };
    Detail {
        title: row.label.to_string(),
        help,
        facts,
        acts: item.acts.clone(),
        notes,
    }
}

fn set(key: &str, value: Value) -> Step {
    Step::settings(SettingsAction::Set {
        key: key.to_string(),
        value,
    })
}

/// What a key does on a stored row's item.
pub(crate) fn row_input(m: &AppModel, row: &Row, item: &Item, input: super::Input) -> Step {
    use super::Input as I;
    let s = &m.settings;
    let sh = shown(m, row);
    if let I::Act('e') = input {
        let file = match sh.source {
            // A project's value: its own file, which LOW never writes (owner decision Q5).
            Source::Project => s
                .layers
                .layer(Scope::Project)
                .map(|l| l.file.clone())
                .unwrap_or_else(|| scope_file(m).0),
            _ => scope_file(m).0,
        };
        return Step::Ask(Ask::Edit {
            file,
            key: row.key().map(str::to_string),
        });
    }
    if let Some(why) = &item.disabled {
        return match input {
            I::Cancel => Step::Nothing,
            _ => Step::Say(why.clone()),
        };
    }
    let Some(key) = row.key() else {
        return match (row.store, input) {
            (Store::PrefsTheme, I::Reset) => {
                let back = default_of(m, row)
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_else(|| "low-dark".into());
                Step::settings(SettingsAction::Theme(back))
            }
            (Store::PrefsShowThinking, I::Enter | I::Space) => {
                Step::settings(SettingsAction::ShowThinking(!s.show_thinking))
            }
            (Store::PrefsShowThinking, I::Reset) => {
                let back = default_of(m, row)
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                Step::settings(SettingsAction::ShowThinking(back))
            }
            _ => Step::Nothing,
        };
    };
    match (row.control, input) {
        (_, I::Reset) => {
            let in_file = match s.scope {
                Scope::ProjectLocal => sh.source == Source::ProjectLocal,
                _ => lookup(&s.layers.user, key).is_some() || item.marks.changed,
            };
            if !in_file {
                return Step::Say(words::ALREADY_DEFAULT.into());
            }
            set(key, Value::Null)
        }
        (Control::Toggle { on, off }, I::Enter | I::Space) => {
            let now_on = sh.value.as_ref() == Some(&on.json());
            set(key, if now_on { off.json() } else { on.json() })
        }
        (
            Control::Segmented(cs) | Control::Picker(cs) | Control::RadioCards(cs),
            I::Enter | I::Space,
        ) => {
            if let Some(i) = item
                .id
                .split_once('#')
                .and_then(|(_, i)| i.parse::<usize>().ok())
            {
                return set(
                    key,
                    cs.get(i).map_or(Value::Null, |c: &Choice| c.value.json()),
                );
            }
            let default = default_of(m, row);
            Step::Edit(Editor::Choice {
                title: row.label.to_string(),
                choices: cs
                    .iter()
                    .map(|c| {
                        let is_default = c.value.json() == default.clone().unwrap_or(Value::Null);
                        let tag = match s.choice_reason(row, c) {
                            Some(_) => Some(words::NOT_HERE.to_string()),
                            None => is_default.then(|| words::DEFAULT.to_lowercase()),
                        };
                        (c.label.to_string(), tag)
                    })
                    .collect(),
                at: choice_of(cs, sh.value.as_ref()).unwrap_or(0),
                filter: cs.len() > 8,
            })
        }
        (Control::Segmented(cs) | Control::Picker(cs) | Control::RadioCards(cs), I::Pick(i)) => {
            match cs.get(i) {
                Some(c) => match s.choice_reason(row, c) {
                    Some(why) => Step::Say(why),
                    None => set(key, c.value.json()),
                },
                None => Step::Nothing,
            }
        }
        (Control::Number { unit, min, max }, I::Enter) => Step::Edit(Editor::Number {
            unit,
            min,
            max,
            float: is_float(row),
            text: sh
                .value
                .as_ref()
                .and_then(Value::as_f64)
                .map(|n| {
                    if n.fract() == 0.0 {
                        (n as i64).to_string()
                    } else {
                        n.to_string()
                    }
                })
                .unwrap_or_default(),
        }),
        (Control::Number { unit, min, max }, I::Text(text)) => {
            let editor = Editor::Number {
                unit,
                min,
                max,
                float: is_float(row),
                text: text.clone(),
            };
            if let Some(p) = super::problem(&editor, &text) {
                return Step::Say(p);
            }
            let t = text.trim();
            let v = if is_float(row) {
                t.parse::<f64>().map(Value::from).unwrap_or(Value::Null)
            } else {
                t.parse::<i64>().map(Value::from).unwrap_or(Value::Null)
            };
            set(key, v)
        }
        (Control::Text { placeholder }, I::Enter) => Step::Edit(Editor::Text {
            placeholder: placeholder.to_string(),
            text: sh.value.as_ref().map(plain).unwrap_or_default(),
        }),
        (Control::Text { .. }, I::Text(text)) => {
            let t = text.trim();
            set(
                key,
                if t.is_empty() {
                    Value::Null
                } else {
                    Value::String(t.into())
                },
            )
        }
        (Control::Path, I::Enter) => Step::Edit(Editor::Path {
            folder: false,
            text: sh.value.as_ref().map(plain).unwrap_or_default(),
        }),
        (Control::Path, I::Text(text)) => set(key, Value::String(text.trim().into())),
        (Control::Rules | Control::Folders | Control::Names, input) => {
            let mut list = s.scope_list(key);
            match (item.kind, input) {
                (Kind::AddEntry, I::Enter) => match row.control {
                    Control::Folders => Step::Edit(Editor::Path {
                        folder: true,
                        text: String::new(),
                    }),
                    Control::Rules => Step::Edit(Editor::Text {
                        placeholder: settings::RULE_PLACEHOLDER.into(),
                        text: String::new(),
                    }),
                    _ => Step::Edit(Editor::Text {
                        placeholder: String::new(),
                        text: String::new(),
                    }),
                },
                (Kind::AddEntry, I::Text(text)) => {
                    let t = text.trim().to_string();
                    if t.is_empty() || list.contains(&t) {
                        return Step::Nothing;
                    }
                    list.push(t);
                    set(key, Value::from(list))
                }
                (Kind::Entry, I::Act('x')) => {
                    list.retain(|e| *e != item.label);
                    set(key, Value::from(list))
                }
                _ => Step::Nothing,
            }
        }
        _ => Step::Nothing,
    }
}

/// Seconds of reading take a decimal.
fn is_float(row: &Row) -> bool {
    row.id == "context.max_read_secs_per_result"
}

/// A question before a change, `y` then doing `then`.
pub(crate) fn confirm(question: String, detail: Option<&str>, then: Step) -> Step {
    Step::Confirm(Confirm {
        question,
        detail: detail.map(str::to_string),
        then: Box::new(then),
    })
}
