//! Settings (ui-spec.md 6.4): every row of every section as data, the page's state, and
//! how each change is written.
//!
//! [`ROWS`] holds the rows of 6.4 with their labels, controls and where each value is kept;
//! the pages draw from it and search reads its words. [`Settings`] is the state the route
//! keeps in the [`AppModel`]: the section, the search, the configuration as the controls
//! show it (every change applied at once), the drafts of fields, errors per row and the
//! writes on the way. Every change is written at once, in place, keeping the user's
//! comments; a write that fails puts the reason in the banner and the control returns to
//! the value last accepted.
//!
//! The keyboard map of Keybindings is [`shortcuts`]: a small table of 7.1 until the shared
//! keymap module exists, after which its names, defaults and conflicts come from there.

use super::action::{ApiKey, AppAction, Effect, Request, UiAction};
use super::chatgpt::{self, CHATGPT, SignInWait};
use super::model::{AppModel, Route, ToastAction};
use super::onboarding::{OnboardingAction, Step};
use crate::keymap::{Action, Chord, Group, Keymap};
use crate::{Theme, words};
use low_types::{
    AccountInfo, InstallUpdate, JobEvent, JobId, KeyCheck, KeyCheckResult, Level, ModelList,
    ModelRow, ProjectFlags, ProjectId, SandboxStatus, SignInResult, SignInState, SignOutResult,
    UpdateInfo, UpdateResult,
};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

// ---------------------------------------------------------------------------------------
// Sections and rows
// ---------------------------------------------------------------------------------------

/// The sections of Settings, as the route names them.
pub use super::model::SettingsSection as Section;

impl Section {
    /// The sections in the navigation's order.
    pub const ALL: [Section; 11] = [
        Section::General,
        Section::Appearance,
        Section::Providers,
        Section::LocalModels,
        Section::Permissions,
        Section::Mcp,
        Section::Keybindings,
        Section::Context,
        Section::Projects,
        Section::Advanced,
        Section::About,
    ];

    /// The navigation row's label and the page's title.
    pub fn title(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Appearance => "Appearance",
            Section::Providers => "Providers",
            Section::LocalModels => "Local models",
            Section::Permissions => "Permissions",
            Section::Mcp => "MCP servers",
            Section::Keybindings => "Keybindings",
            Section::Context => "Context",
            Section::Projects => "Projects",
            Section::Advanced => "Advanced",
            Section::About => "About",
        }
    }

    /// The navigation row's icon, by its name in the token file.
    pub fn icon(self) -> &'static str {
        match self {
            Section::General => "settings",
            Section::Appearance => "contrast",
            Section::Providers => "key",
            Section::LocalModels => "chip",
            Section::Permissions => "shield",
            Section::Mcp => "server",
            Section::Keybindings => "keyboard",
            Section::Context => "context",
            Section::Projects => "folder",
            Section::Advanced => "terminal",
            Section::About => "info",
        }
    }

    /// The lines under the page's title. 6.4 words them for Providers only (its mockup).
    pub fn intro(self) -> Option<&'static str> {
        match self {
            Section::Providers => Some(
                "Where models come from. Keys are kept in the system keychain or read from \
                 your environment, never from config.toml.",
            ),
            _ => None,
        }
    }
}

/// A value in the rows table: what a choice or a toggle stores.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum V {
    Str(&'static str),
    Int(i64),
    Bool(bool),
    /// Left out of config.toml (the schema's default).
    Null,
}

impl V {
    pub fn json(self) -> Value {
        match self {
            V::Str(s) => Value::String(s.into()),
            V::Int(i) => Value::from(i),
            V::Bool(b) => Value::Bool(b),
            V::Null => Value::Null,
        }
    }
}

/// One choice of a segmented control, picker or group of radio cards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    pub value: V,
    pub label: &'static str,
    /// A radio card's description.
    pub detail: Option<&'static str>,
}

pub(crate) const fn c(value: V, label: &'static str) -> Choice {
    Choice {
        value,
        label,
        detail: None,
    }
}

/// The control a row has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    /// A toggle storing `on` or `off`.
    Toggle {
        on: V,
        off: V,
    },
    Segmented(&'static [Choice]),
    /// An outlined picker.
    Picker(&'static [Choice]),
    RadioCards(&'static [Choice]),
    /// A number field with its unit and range.
    Number {
        unit: &'static str,
        min: i64,
        max: i64,
    },
    /// "Automatic" or "Fixed", and with Fixed a number field (`local.port`).
    Port,
    /// The grid of theme cards.
    Themes,
    /// A picker of the themes.
    ThemePicker,
    /// A picker of the models known.
    Models,
    /// A list of permission rules, each checked by the engine's parser before it is added.
    Rules,
    /// A list of folders, added with the folder chooser.
    Folders,
    /// A list of names typed into a field.
    Names,
    /// A path shown read-only, with "Locate…".
    Path,
    /// Shown, not changed.
    Fact,
    /// Buttons only.
    Actions,
    /// A line of text, with what an empty one means (the terminal's `app.editor`).
    Text {
        placeholder: &'static str,
    },
}

/// Where a row's value is kept.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Store {
    /// A key of config.toml by its dotted path.
    Config(&'static str),
    /// `ui.toml`'s `theme`.
    PrefsTheme,
    /// `ui.toml`'s `show_thinking`.
    PrefsShowThinking,
    /// Nothing is kept ("n/a" in 6.4).
    None,
    /// 6.4 names a place config.toml does not have, so the row cannot be changed.
    Unavailable(&'static str),
}

/// One row of a Settings page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    /// The config key for rows that store one, else a name of its own.
    pub id: &'static str,
    pub section: Section,
    /// The `subheading` title of the group of cards the row starts or sits in.
    pub group: Option<&'static str>,
    pub label: &'static str,
    /// The description under the label, or the help line under the control.
    pub detail: Option<&'static str>,
    pub control: Control,
    pub store: Store,
    /// What the control shows while config.toml leaves the key out, when that is not off
    /// or empty: the schema's default (`tools.web_search` is on), as `settings.get` does
    /// not write defaults.
    pub default: Option<V>,
    /// Which interfaces draw the row (plan-tui-settings 1.2).
    pub shows: Shows,
    /// When a change of the row reaches a session (plan-tui-settings 2.8).
    pub applies: Applies,
}

/// Which interfaces draw a row. The terminal shows every row: an `Apps` row on its
/// Desktop app page, as a setting of the LOW app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Shows {
    /// The two apps and the terminal.
    #[default]
    All,
    /// A setting of the LOW app (`[app]`, `[app.notify]`, the app's look).
    Apps,
    /// Only the terminal draws it: what plain `low` opens, the wheel, the terminal's
    /// launch (plan-tui-settings 1.5; owner decision Q2 gave the apps the rest).
    Terminal,
}

/// When a change reaches a session (plan-tui-settings 2.8). The inspector and the foot
/// say [`Applies::words`]; after a change that does not apply at once, the status line
/// says [`Applies::saved`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Applies {
    /// At once, also in an open session (`Op::Reconfigure`).
    Now,
    /// From a session's next context: a compaction, /clear or a change of model, so the
    /// prompt cache is not broken in the middle of one.
    NextContext,
    /// To sessions opened afterwards.
    #[default]
    NewSessions,
    /// The next time a local model loads.
    NextLoad,
    /// When LOW restarts.
    Restart,
    /// In the LOW app.
    App,
}

impl Applies {
    pub const ALL: [Applies; 6] = [
        Applies::Now,
        Applies::NextContext,
        Applies::NewSessions,
        Applies::NextLoad,
        Applies::Restart,
        Applies::App,
    ];

    /// The inspector's "Applies" line.
    pub fn words(self) -> &'static str {
        match self {
            Applies::Now => "now",
            Applies::NextContext => "from a session's next context",
            Applies::NewSessions => "to sessions opened afterwards",
            Applies::NextLoad => "the next time a model loads",
            Applies::Restart => "when LOW restarts",
            Applies::App => "in the LOW app",
        }
    }

    /// The short form for the foot: "now", "next context", "new sessions", "next load",
    /// "restart", "the app".
    pub fn tag(self) -> &'static str {
        match self {
            Applies::Now => "now",
            Applies::NextContext => "next context",
            Applies::NewSessions => "new sessions",
            Applies::NextLoad => "next load",
            Applies::Restart => "restart",
            Applies::App => "the app",
        }
    }

    /// The status line after a change, when the change does not apply at once.
    pub fn saved(self) -> Option<&'static str> {
        match self {
            Applies::Now | Applies::App => None,
            Applies::NextContext => Some(
                "Saved. It applies from this session's next context: a compaction, /clear or \
                 a change of model.",
            ),
            Applies::NewSessions => {
                Some("Saved. It applies to sessions opened afterwards, not to this one.")
            }
            Applies::NextLoad => Some("Saved. It applies the next time a model loads."),
            Applies::Restart => Some("Saved. It takes effect when LOW restarts."),
        }
    }

    /// The sentence an app's page shows under a row or a group whose change does not
    /// apply at once: "A change applies to sessions opened afterwards." `None` for
    /// [`Applies::Now`] and [`Applies::App`].
    pub fn note(self) -> Option<&'static str> {
        match self {
            Applies::Now | Applies::App => None,
            Applies::NextContext => Some("A change applies from a session's next context."),
            Applies::NewSessions => Some(SANDBOX_APPLIES),
            Applies::NextLoad => Some("A change applies the next time a model loads."),
            Applies::Restart => Some("A change takes effect when LOW restarts."),
        }
    }

    /// Its name in the fixtures: `now`, `next_context`, `new_sessions`, `next_load`,
    /// `restart`, `app`.
    pub fn name(self) -> &'static str {
        match self {
            Applies::Now => "now",
            Applies::NextContext => "next_context",
            Applies::NewSessions => "new_sessions",
            Applies::NextLoad => "next_load",
            Applies::Restart => "restart",
            Applies::App => "app",
        }
    }
}

impl Shows {
    /// Its name in the fixtures: `all`, `apps`, `terminal`.
    pub fn name(self) -> &'static str {
        match self {
            Shows::All => "all",
            Shows::Apps => "apps",
            Shows::Terminal => "terminal",
        }
    }
}

impl Row {
    /// The config.toml key, for rows kept there.
    pub fn key(&self) -> Option<&'static str> {
        match self.store {
            Store::Config(k) => Some(k),
            _ => None,
        }
    }

    pub fn choices(&self) -> &'static [Choice] {
        match self.control {
            Control::Segmented(c) | Control::Picker(c) | Control::RadioCards(c) => c,
            _ => &[],
        }
    }

    /// The words search looks at.
    pub fn words(&self) -> String {
        match self.detail {
            Some(d) => format!("{} {d}", self.label),
            None => self.label.to_string(),
        }
    }
}

pub(crate) const BOOL: Control = Control::Toggle {
    on: V::Bool(true),
    off: V::Bool(false),
};

pub(crate) const fn row(
    id: &'static str,
    section: Section,
    label: &'static str,
    control: Control,
    store: Store,
) -> Row {
    Row {
        id,
        section,
        group: None,
        label,
        detail: None,
        control,
        store,
        default: None,
        shows: Shows::All,
        applies: Applies::NewSessions,
    }
}

/// A setting of the LOW app: the terminal shows it on its Desktop app page, and a change
/// applies in the app.
pub(crate) const fn apps_only(mut r: Row) -> Row {
    r.shows = Shows::Apps;
    r.applies = Applies::App;
    r
}

/// A row whose change applies other than to new sessions.
pub(crate) const fn applies(mut r: Row, a: Applies) -> Row {
    r.applies = a;
    r
}

pub(crate) const fn with_default(mut r: Row, value: V) -> Row {
    r.default = Some(value);
    r
}

pub(crate) const fn with_detail(mut r: Row, detail: &'static str) -> Row {
    r.detail = Some(detail);
    r
}

pub(crate) const fn in_group(mut r: Row, group: &'static str) -> Row {
    r.group = Some(group);
    r
}

/// The group of Settings › General that holds the attached-files rows (plan-attachments
/// 7.12).
pub const ATTACHED_FILES: &str = "Attached files";
/// The note behind "Image detail"'s info button.
pub const IMAGE_DETAIL_HELP: &str = "Automatic sends up to what the model reads, 2576 px on \
     newer Claude models. Standard stops at 1568 px and uses about a third of the tokens.";
/// The note behind "PDFs"' info button.
pub const PDF_HELP: &str = "Automatic sends a small PDF as it is and a large one as its text.";

/// The sentence under "Default view" (6.2: the terminal view's limits).
pub const TERMINAL_LIMITS: &str = "Screen readers get the terminal view as one block of text \
     and are not told about changes; the rich view is the accessible one. Input methods, wide \
     characters and selection work but are simpler than in a terminal emulator.";

/// What low-memory mode turns off (10.3).
pub const LOW_MEMORY_EFFECT: &str = "Low-memory mode leaves room for a local model: the app \
     keeps fewer messages of each session and fewer sessions ready, draws less often, and \
     turns off code colours, shadows and animations.";

/// The line under "Check for updates" (General; decision O11: there is no schedule).
pub const REASONING_HELP: &str = "Progress notes are the short updates the model writes \
     between steps. A change applies from a session's next context: the provider reads the \
     conversation again for it.";

pub const CACHE_HELP: &str = "How long the provider keeps the instructions and the \
     conversation ready to read again cheaply. An hour costs more to write and saves the \
     whole re-read after a pause. A change applies from a session's next context.";

pub const NARRATE_HELP: &str = "After five steps in a row with nothing said, LOW asks the \
     model to say in a few words what it is doing.";

/// The line under "On this computer" (`agents.local_parallel`).
pub const LOCAL_AGENTS_HELP: &str = "How many sub-agents work at the same time on a local \
     model. It comes from this computer's memory and cores and the model's size, at most 24, \
     and is set when the model loads.";

/// What "On this computer" (`agents.local_parallel`) shows: how many sub-agents work at
/// once on a local model, from `config` (`[agents] enabled` and `local`) and `now`, the
/// local model loaded now and how many sub-agents its server runs beside the conversation
/// (`low_core::local::agents_now`): "Up to 3 at once with qwen3-8b".
pub fn local_agents_words(config: &Value, now: Option<(&str, u32)>) -> String {
    let flag = |k: &str, default: bool| {
        config
            .pointer(&format!("/agents/{k}"))
            .and_then(Value::as_bool)
            .unwrap_or(default)
    };
    if !(flag("enabled", true) && flag("local", false)) {
        return words::AGENTS_HERE_OFF.into();
    }
    match now {
        None => words::AGENTS_HERE_UNKNOWN.into(),
        Some((_, 0 | 1)) => words::AGENTS_HERE_ONE.into(),
        Some((model, n)) => words::fill(
            words::AGENTS_HERE_UP_TO,
            &[("n", &n.to_string()), ("model", model)],
        ),
    }
}

/// The line under "Most steps for one message" (`[agent] max_steps`).
pub const MAX_STEPS_HELP: &str = "Model requests one message may make. At the limit LOW asks \
     the model, once more and without tools, what is done and what is not. Applies from the \
     next message.";

pub const UPDATES_HELP: &str = "LOW asks its releases page only when you click.";

/// The line under "Let cloud models search the web".
/// The ChatGPT plan card's toggle (`[providers.<id>] web_search`), and its note.
pub const PLAN_SEARCH: &str = "Let ChatGPT search the web";
pub const PLAN_SEARCH_NOTE: &str = "Uses ChatGPT's own web search. Off by default.";

/// What the plan's card says when models refused its web search (remembered in
/// `refusals.toml`): "ChatGPT plan: web search is not available for gpt-6-luna." `None`
/// when none did.
pub fn search_refused_line(models: &[String]) -> Option<String> {
    let list = match models {
        [] => return None,
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    Some(format!(
        "ChatGPT plan: web search is not available for {list}."
    ))
}

pub const WEB_SEARCH_HELP: &str = "Claude, and a ChatGPT plan with its own search setting on, can search the web; searches do not ask first. Local models never search.";

/// Why "Check now" and "Check for updates" are disabled while LOW has no releases address
/// (`low_core::update::RELEASES_API`), as About's links say.
pub const UPDATES_REASON: &str = "LOW has no public address yet.";

/// The button of a check that found a newer version.
pub const OPEN_RELEASE: &str = "Open the release page";

/// The line above the rule cards.
pub const RULES_HELP: &str =
    "A rule is tool(pattern). * matches anything. Deny wins over ask, and ask wins over allow.";

/// The placeholder of a rule card's field.
pub const RULE_PLACEHOLDER: &str = "bash(cargo test*)";

/// The line under the default mode's cards.
pub const AUTO_MODE_NOTE: &str = "Auto mode is offered when the sandbox is on and its check \
passes; otherwise only when LOW is started with --dangerously-auto.";

/// The detail of "Run commands in the OS sandbox".
pub const SANDBOX_HELP: &str = "Commands can write only to the project, LOW's session and \
     temporary folders and the folders below.";

/// `[sandbox] network`'s three states: `false`, `true` and `"allowlist"`, as config.toml
/// writes them (an older file's bool reads the same).
pub const NET_MODES: &[Choice] = &[
    c(V::Bool(false), "Off"),
    c(V::Bool(true), "On"),
    c(V::Str("allowlist"), "Allowlist"),
];

/// The value of the allowlist among [`NET_MODES`].
pub const ALLOWLIST: &str = "allowlist";

/// What Settings › Permissions › Sandbox says on Windows, where LOW has no OS sandbox
/// (the Windows sandbox did not ship; plan-windows-shell 2.2), while the status does not
/// say it already.
pub fn sandbox_none_on_windows() -> String {
    format!("{}. {}", words::SANDBOX_NONE_WINDOWS, words::SANDBOX_WSL)
}

/// One of LOW's named sets of domains for the allowlist (`[sandbox] allow_sets`), as
/// Settings offers it: a switch with its domains. The same as `low_core::netproxy::sets::ALL`
/// (a test in low-tui checks).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllowSet {
    /// As config.toml writes it: `rust`.
    pub name: &'static str,
    pub label: &'static str,
    /// Each covers its subdomains.
    pub domains: &'static [&'static str],
    /// A line beside the switch, when the set needs one.
    pub note: Option<&'static str>,
}

/// Every set, in the order Settings shows them; all off until chosen.
pub const ALLOW_SETS: &[AllowSet] = &[
    AllowSet {
        name: "rust",
        label: words::SET_RUST,
        domains: &[
            "crates.io",
            "static.crates.io",
            "index.crates.io",
            "static.rust-lang.org",
        ],
        note: None,
    },
    AllowSet {
        name: "npm",
        label: words::SET_NPM,
        domains: &["registry.npmjs.org"],
        note: None,
    },
    AllowSet {
        name: "python",
        label: words::SET_PYTHON,
        domains: &["pypi.org", "files.pythonhosted.org"],
        note: None,
    },
    AllowSet {
        name: "go",
        label: words::SET_GO,
        domains: &["proxy.golang.org", "sum.golang.org"],
        note: None,
    },
    AllowSet {
        name: "maven",
        label: words::SET_MAVEN,
        domains: &["repo.maven.apache.org", "repo1.maven.org"],
        note: None,
    },
    AllowSet {
        name: "rubygems",
        label: words::SET_RUBYGEMS,
        domains: &["rubygems.org"],
        note: None,
    },
    AllowSet {
        name: "nuget",
        label: words::SET_NUGET,
        domains: &["api.nuget.org", "globalcdn.nuget.org"],
        note: None,
    },
    AllowSet {
        name: "github",
        label: words::SET_GITHUB,
        domains: &["github.com", "githubusercontent.com"],
        note: Some(words::SET_GITHUB_NOTE),
    },
];

impl AllowSet {
    /// What its switch says under the label: the domains, then its note.
    pub fn line(&self) -> String {
        let domains = self.domains.join(", ");
        match self.note {
            Some(n) => format!("{domains}. {n}."),
            None => domains,
        }
    }
}

/// `[sandbox] allow_sets` with `name` turned on or off, in [`ALLOW_SETS`]' order; a name
/// LOW does not know is kept at the end.
pub fn sets_with(list: &[String], name: &str, on: bool) -> Vec<String> {
    let has = |n: &str| list.iter().any(|l| l.eq_ignore_ascii_case(n));
    let mut out: Vec<String> = ALLOW_SETS
        .iter()
        .filter(|s| if s.name == name { on } else { has(s.name) })
        .map(|s| s.name.to_string())
        .collect();
    out.extend(
        list.iter()
            .filter(|l| !ALLOW_SETS.iter().any(|s| s.name.eq_ignore_ascii_case(l)))
            .cloned(),
    );
    out
}

/// The system a frontend runs on, for the rows and lines that depend on it. Its default
/// is this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Mac,
    Linux,
    Windows,
}

impl Default for Os {
    fn default() -> Os {
        Os::current()
    }
}

impl Os {
    pub fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        }
    }
}

/// Rows only Windows shows: the shell commands run in, and where it is.
pub fn windows_only(id: &str) -> bool {
    matches!(id, "shell.windows" | "shell.path")
}

/// Whether a row is drawn on `os`.
pub fn shown_on(row: &Row, os: Os) -> bool {
    os == Os::Windows || !windows_only(row.id)
}

/// Why the network's Allowlist cannot be chosen here: only Seatbelt (macOS) and
/// bubblewrap (Linux) hold commands to LOW's proxy (plan-windows-shell 2.5, decision 11).
pub fn allowlist_reason(os: Os, status: Option<&SandboxStatus>) -> Option<&'static str> {
    use low_types::{SandboxKind as K, SandboxState as St};
    if os == Os::Windows {
        return Some(words::ALLOWLIST_NOT_ON_WINDOWS);
    }
    let s = status?;
    match s.kind {
        K::Landlock => Some(words::ALLOWLIST_NEEDS_BWRAP),
        K::Restricted => Some(words::ALLOWLIST_NOT_ON_WINDOWS),
        K::None if os == Os::Linux && s.state == St::Unavailable => {
            Some(words::ALLOWLIST_NEEDS_BWRAP)
        }
        _ => None,
    }
}

/// The lines Settings › Permissions › Sandbox adds under the status: on Windows that LOW
/// has no sandbox there, the allowlist as the sandbox holds it (`SandboxStatus.net`, with
/// the sets and domains chosen), and how the attached-file readers are held
/// (`SandboxStatus.readers`).
pub fn sandbox_lines(
    os: Os,
    status: Option<&SandboxStatus>,
    sets: usize,
    domains: usize,
) -> Vec<String> {
    let mut out = Vec::new();
    // An unavailable sandbox's reason and remedy say it already.
    if os == Os::Windows && status.is_none_or(|s| s.state != low_types::SandboxState::Unavailable) {
        out.push(sandbox_none_on_windows());
    }
    if let Some(s) = status {
        if s.net == Some(low_types::NetMode::Allowlist) {
            out.push(words::fill(
                words::NETWORK_ALLOWLIST,
                &[
                    ("sets", &sets.to_string()),
                    ("domains", &domains.to_string()),
                ],
            ));
        }
        if let Some(r) = &s.readers {
            out.push(format!("{}: {r}", words::READERS));
        }
    }
    out
}

/// What a change of `[sandbox]` does to sessions already open.
pub const SANDBOX_APPLIES: &str = "A change applies to sessions opened afterwards.";

/// "Always protected".
pub const PROTECTED: &str = "~/.ssh, ~/.aws, ~/.gnupg, the keychain and similar stores cannot \
     be read or written, whatever the rules say. A .env file always asks unless a rule names it.";

/// The help of "Longest tool result, local models".
pub const READ_SECS_HELP: &str = "Output is cut to what the model reads in this time, between \
     600 and 4,000 tokens. The rest is saved to a file the model can page through.";

/// The line at the foot of Providers.
pub const SAVED_IN_PLACE: &str = "Saved to config.toml in place; your comments are kept.";

/// The licence line of About.
pub const LICENSE: &str = "MIT or Apache-2.0";

/// The privacy line of About.
pub const PRIVACY: &str = "No telemetry. Requests go only to the providers you set up, and to \
     Hugging Face when you download a model.";

/// The effort levels of 5.17, and "Default": left out of config.toml.
/// `[cache]`'s lifetimes (`CacheTtl`).
pub const TTLS: &[Choice] = &[c(V::Str("5m"), "5 minutes"), c(V::Str("1h"), "1 hour")];

pub const EFFORTS: &[Choice] = &[
    c(V::Null, "Default"),
    c(V::Str("off"), "Off"),
    c(V::Str("low"), "Low"),
    c(V::Str("medium"), "Medium"),
    c(V::Str("high"), "High"),
    c(V::Str("xhigh"), "Extra high"),
    c(V::Str("max"), "Max"),
];

/// The default modes with the descriptions of the mode picker (5.17).
pub const MODES: &[Choice] = &[
    Choice {
        value: V::Str("plan"),
        label: "Plan",
        detail: Some("Read-only. LOW proposes, you decide."),
    },
    Choice {
        value: V::Str("ask"),
        label: "Ask",
        detail: Some("Edits and commands ask first."),
    },
    Choice {
        value: V::Str("accept-edits"),
        label: "Accept edits",
        detail: Some("Edits inside the project run. Commands still ask."),
    },
    Choice {
        value: V::Str("allow-all"),
        label: "Allow everything",
        detail: Some("Applies only in folders where it was confirmed."),
    },
];

const PERCENT: Control = Control::Number {
    unit: "%",
    min: 0,
    max: 100,
};
const TOKENS: Control = Control::Number {
    unit: "tokens",
    min: 0,
    max: u32::MAX as i64,
};

use Section as S;

/// Every row of 6.4 that is not listed by the host (providers, projects) or the keyboard
/// map (shortcuts), in page order.
pub static ROWS: &[Row] = &[
    // General
    apps_only(with_detail(
        row(
            "app.default_view",
            S::General,
            "Default view",
            Control::Segmented(&[c(V::Str("rich"), "Rich"), c(V::Str("terminal"), "Terminal")]),
            Store::Config("app.default_view"),
        ),
        TERMINAL_LIMITS,
    )),
    apps_only(row(
        "app.on_start",
        S::General,
        "When LOW starts",
        Control::Picker(&[
            c(V::Str("reopen"), "Reopen the last sessions"),
            c(V::Str("new"), "Start with a new session"),
        ]),
        Store::Config("app.on_start"),
    )),
    // Web search for cloud models (plan-frontier 3.3).
    applies(
        with_default(
            with_detail(
                row(
                    "tools.web_search",
                    S::General,
                    "Let cloud models search the web",
                    BOOL,
                    Store::Config("tools.web_search"),
                ),
                WEB_SEARCH_HELP,
            ),
            V::Bool(true),
        ),
        Applies::NextContext,
    ),
    apps_only(row(
        "app.send_key",
        S::General,
        "Send with",
        Control::Segmented(&[
            c(V::Str("enter"), "Enter"),
            c(V::Str("mod_enter"), "Mod+Enter"),
        ]),
        Store::Config("app.send_key"),
    )),
    apps_only(row(
        "app.notify.finished",
        S::General,
        "Notify when a session finishes",
        BOOL,
        Store::Config("app.notify.finished"),
    )),
    apps_only(row(
        "app.notify.needs_user",
        S::General,
        "Notify when a session needs approval or asks",
        BOOL,
        Store::Config("app.notify.needs_user"),
    )),
    apps_only(row(
        "app.notify.failed",
        S::General,
        "Notify when a session fails",
        BOOL,
        Store::Config("app.notify.failed"),
    )),
    apps_only(row(
        "app.notify.downloads",
        S::General,
        "Notify when a download finishes",
        BOOL,
        Store::Config("app.notify.downloads"),
    )),
    apps_only(row(
        "app.notify.background_only",
        S::General,
        "Only when LOW is in the background",
        BOOL,
        Store::Config("app.notify.background_only"),
    )),
    apps_only(row(
        "app.notify.sound",
        S::General,
        "Play a sound",
        BOOL,
        Store::Config("app.notify.sound"),
    )),
    // Attached files (plan-attachments 6.5, 7.12).
    in_group(
        with_default(
            with_detail(
                row(
                    "attachments.image_detail",
                    S::General,
                    "Image detail",
                    Control::Picker(&[
                        c(V::Str("auto"), "Automatic"),
                        c(V::Str("standard"), "Standard"),
                    ]),
                    Store::Config("attachments.image_detail"),
                ),
                IMAGE_DETAIL_HELP,
            ),
            V::Str("auto"),
        ),
        ATTACHED_FILES,
    ),
    in_group(
        with_default(
            with_detail(
                row(
                    "attachments.pdf",
                    S::General,
                    "PDFs",
                    Control::Picker(&[
                        c(V::Str("auto"), "Automatic"),
                        c(V::Str("native"), "Always the original"),
                        c(V::Str("text"), "Always as text"),
                    ]),
                    Store::Config("attachments.pdf"),
                ),
                PDF_HELP,
            ),
            V::Str("auto"),
        ),
        ATTACHED_FILES,
    ),
    applies(
        in_group(
            with_default(
                row(
                    "attachments.strip_metadata",
                    S::General,
                    "Remove location and camera details from images",
                    BOOL,
                    Store::Config("attachments.strip_metadata"),
                ),
                V::Bool(true),
            ),
            ATTACHED_FILES,
        ),
        Applies::Restart,
    ),
    in_group(
        row(
            "attachments.storage",
            S::General,
            "Storage",
            Control::Actions,
            Store::None,
        ),
        ATTACHED_FILES,
    ),
    row(
        "general.low_command",
        S::General,
        "The low command",
        Control::Fact,
        Store::None,
    ),
    with_detail(
        row(
            "app.check_updates",
            S::General,
            "Check for updates",
            Control::Actions,
            Store::None,
        ),
        UPDATES_HELP,
    ),
    // Appearance
    applies(
        row(
            "theme",
            S::Appearance,
            "Theme",
            Control::Themes,
            Store::PrefsTheme,
        ),
        Applies::Now,
    ),
    apps_only(row(
        "ui.follow_system",
        S::Appearance,
        "Follow the system's light or dark setting",
        BOOL,
        Store::Config("ui.follow_system"),
    )),
    apps_only(row(
        "ui.theme_light",
        S::Appearance,
        "Light theme",
        Control::ThemePicker,
        Store::Config("ui.theme_light"),
    )),
    apps_only(row(
        "ui.theme_dark",
        S::Appearance,
        "Dark theme",
        Control::ThemePicker,
        Store::Config("ui.theme_dark"),
    )),
    apps_only(row(
        "app.density",
        S::Appearance,
        "Density",
        Control::Segmented(&[
            c(V::Str("comfortable"), "Comfortable"),
            c(V::Str("compact"), "Compact"),
        ]),
        Store::Config("app.density"),
    )),
    apps_only(row(
        "app.text_scale",
        S::Appearance,
        "Text size",
        Control::Segmented(&[
            c(V::Int(85), "85 %"),
            c(V::Int(92), "92 %"),
            c(V::Int(100), "100 %"),
            c(V::Int(110), "110 %"),
            c(V::Int(125), "125 %"),
            c(V::Int(150), "150 %"),
        ]),
        Store::Config("app.text_scale"),
    )),
    apps_only(with_detail(
        row(
            "app.wide_transcript",
            S::Appearance,
            "Wide transcript",
            BOOL,
            Store::Config("app.wide_transcript"),
        ),
        "A transcript column 960 points wide instead of 760.",
    )),
    applies(
        row(
            "show_thinking",
            S::Appearance,
            "Show reasoning",
            BOOL,
            Store::PrefsShowThinking,
        ),
        Applies::Now,
    ),
    applies(
        with_detail(
            row(
                "ui.reasoning",
                S::Appearance,
                "What reasoning shows",
                Control::Picker(&[
                    c(V::Str("notes"), "Progress notes"),
                    c(V::Str("summaries"), "Summaries"),
                    c(V::Str("off"), "Nothing"),
                ]),
                Store::Config("ui.reasoning"),
            ),
            REASONING_HELP,
        ),
        Applies::NextContext,
    ),
    apps_only(row(
        "app.tool_steps",
        S::Appearance,
        "Tool steps",
        Control::Picker(&[
            c(V::Str("grouped"), "Steps"),
            c(V::Str("each"), "Each on its own row"),
            c(V::Str("open"), "Open"),
        ]),
        Store::Config("app.tool_steps"),
    )),
    apps_only(row(
        "app.wrap_code",
        S::Appearance,
        "Wrap code",
        BOOL,
        Store::Config("app.wrap_code"),
    )),
    applies(
        row(
            "app.reduce_motion",
            S::Appearance,
            "Reduce motion",
            BOOL,
            Store::Config("app.reduce_motion"),
        ),
        Applies::Now,
    ),
    apps_only(row(
        "app.motion",
        S::Appearance,
        "Motion",
        Control::Picker(&[
            c(V::Str("auto"), "Automatic"),
            c(V::Str("full"), "Full"),
            c(V::Str("balanced"), "Balanced"),
            c(V::Str("reduced"), "Reduced"),
        ]),
        Store::Config("app.motion"),
    )),
    apps_only(row(
        "app.intro",
        S::Appearance,
        "Launch animation",
        Control::Picker(&[
            c(V::Str("always"), "Every launch"),
            c(V::Str("once"), "Once"),
            c(V::Str("never"), "Never"),
        ]),
        Store::Config("app.intro"),
    )),
    apps_only(with_detail(
        row(
            "app.low_memory",
            S::Appearance,
            "Low-memory mode",
            Control::Picker(&[
                c(V::Str("auto"), "Automatic"),
                c(V::Str("on"), "On"),
                c(V::Str("off"), "Off"),
            ]),
            Store::Config("app.low_memory"),
        ),
        LOW_MEMORY_EFFECT,
    )),
    // Providers
    in_group(
        with_detail(
            row(
                "default_model",
                S::Providers,
                "Default model",
                Control::Models,
                Store::Config("default_model"),
            ),
            "Used for new sessions",
        ),
        "Defaults",
    ),
    in_group(
        with_detail(
            row(
                "default_effort",
                S::Providers,
                "Default effort",
                Control::Picker(EFFORTS),
                Store::Config("default_effort"),
            ),
            "How hard the model thinks, when it can be set",
        ),
        "Defaults",
    ),
    // Local models
    applies(
        row(
            "local.server_binary",
            S::LocalModels,
            "llama-server program",
            Control::Path,
            Store::Config("local.server_binary"),
        ),
        Applies::NextLoad,
    ),
    applies(
        row(
            "local.keep_alive",
            S::LocalModels,
            "Keep models loaded",
            Control::Picker(&[
                c(V::Str("session"), "Until LOW quits"),
                c(V::Str("always"), "Always"),
            ]),
            Store::Config("local.keep_alive"),
        ),
        Applies::NextLoad,
    ),
    applies(
        row(
            "local.port",
            S::LocalModels,
            "Port",
            Control::Port,
            Store::Config("local.port"),
        ),
        Applies::NextLoad,
    ),
    applies(
        row(
            "local.gpu_headroom_mib",
            S::LocalModels,
            "Memory kept free for the system",
            Control::Number {
                unit: "MiB",
                min: 0,
                max: u32::MAX as i64,
            },
            Store::Config("local.gpu_headroom_mib"),
        ),
        Applies::NextLoad,
    ),
    row(
        "local.models_folder",
        S::LocalModels,
        "Models folder",
        Control::Actions,
        Store::None,
    ),
    row(
        "local.hf_token",
        S::LocalModels,
        "Hugging Face token",
        Control::Fact,
        Store::None,
    ),
    // Permissions
    in_group(
        with_detail(
            row(
                "permissions.default_mode",
                S::Permissions,
                "Default mode",
                Control::RadioCards(MODES),
                Store::Config("permissions.default_mode"),
            ),
            AUTO_MODE_NOTE,
        ),
        "Default mode",
    ),
    in_group(
        with_detail(
            row(
                "sandbox.enabled",
                S::Permissions,
                "Run commands in the OS sandbox",
                BOOL,
                Store::Config("sandbox.enabled"),
            ),
            SANDBOX_HELP,
        ),
        "Sandbox",
    ),
    in_group(
        with_default(
            with_detail(
                row(
                    "sandbox.network",
                    S::Permissions,
                    words::NETWORK_LABEL,
                    Control::Picker(NET_MODES),
                    Store::Config("sandbox.network"),
                ),
                words::NETWORK_HELP,
            ),
            V::Bool(false),
        ),
        "Sandbox",
    ),
    in_group(
        with_detail(
            row(
                "sandbox.status",
                S::Permissions,
                "Sandbox status",
                Control::Fact,
                Store::None,
            ),
            SANDBOX_APPLIES,
        ),
        "Sandbox",
    ),
    applies(
        in_group(
            row(
                "permissions.allow",
                S::Permissions,
                "Allow",
                Control::Rules,
                Store::Config("permissions.allow"),
            ),
            "Rules",
        ),
        Applies::Now,
    ),
    applies(
        in_group(
            row(
                "permissions.ask",
                S::Permissions,
                "Ask first",
                Control::Rules,
                Store::Config("permissions.ask"),
            ),
            "Rules",
        ),
        Applies::Now,
    ),
    applies(
        in_group(
            row(
                "permissions.deny",
                S::Permissions,
                "Deny",
                Control::Rules,
                Store::Config("permissions.deny"),
            ),
            "Rules",
        ),
        Applies::Now,
    ),
    applies(
        in_group(
            row(
                "permissions.add_dirs",
                S::Permissions,
                "Folders LOW may also write to",
                Control::Folders,
                Store::Config("permissions.add_dirs"),
            ),
            "Folders LOW may also write to",
        ),
        Applies::Now,
    ),
    in_group(
        with_detail(
            row(
                "permissions.protected",
                S::Permissions,
                "Always protected",
                Control::Fact,
                Store::None,
            ),
            PROTECTED,
        ),
        "Always protected",
    ),
    // Context
    applies(
        with_detail(
            row(
                "context.auto_compact",
                S::Context,
                "Compact automatically",
                BOOL,
                Store::Config("context.auto_compact"),
            ),
            "Off: LOW only suggests it.",
        ),
        Applies::Now,
    ),
    applies(
        row(
            "context.warn_pct",
            S::Context,
            "Warn at",
            PERCENT,
            Store::Config("context.warn_pct"),
        ),
        Applies::Now,
    ),
    applies(
        row(
            "context.compact_pct_local",
            S::Context,
            "Compact at, local models",
            PERCENT,
            Store::Config("context.compact_pct_local"),
        ),
        Applies::Now,
    ),
    applies(
        row(
            "context.compact_pct_cloud",
            S::Context,
            "Compact at, cloud models",
            PERCENT,
            Store::Config("context.compact_pct_cloud"),
        ),
        Applies::Now,
    ),
    applies(
        with_detail(
            row(
                "context.max_read_secs_per_result",
                S::Context,
                "Longest tool result, local models",
                Control::Number {
                    unit: "s",
                    min: 0,
                    max: u32::MAX as i64,
                },
                Store::Config("context.max_read_secs_per_result"),
            ),
            READ_SECS_HELP,
        ),
        Applies::Now,
    ),
    applies(
        row(
            "context.cloud_result_cap",
            S::Context,
            "Longest tool result, cloud models",
            TOKENS,
            Store::Config("context.cloud_result_cap"),
        ),
        Applies::Now,
    ),
    applies(
        row(
            "context.cloud_max_tokens",
            S::Context,
            "Largest window for cloud models",
            TOKENS,
            Store::Config("context.cloud_max_tokens"),
        ),
        Applies::Now,
    ),
    applies(
        row(
            "memory.files",
            S::Context,
            "Memory files",
            Control::Names,
            Store::Config("memory.files"),
        ),
        Applies::NextContext,
    ),
    applies(
        row(
            "memory.budget_local",
            S::Context,
            "Memory budget, local",
            TOKENS,
            Store::Config("memory.budget_local"),
        ),
        Applies::NextContext,
    ),
    applies(
        row(
            "memory.budget_cloud",
            S::Context,
            "Memory budget, cloud",
            TOKENS,
            Store::Config("memory.budget_cloud"),
        ),
        Applies::NextContext,
    ),
    applies(
        in_group(
            with_detail(
                row(
                    "cache.stable_ttl",
                    S::Context,
                    "Keep the instructions cached for",
                    Control::Picker(TTLS),
                    Store::Config("cache.stable_ttl"),
                ),
                CACHE_HELP,
            ),
            "Prompt cache",
        ),
        Applies::NextContext,
    ),
    applies(
        in_group(
            row(
                "cache.tail_ttl",
                S::Context,
                "Keep the conversation cached for",
                Control::Picker(TTLS),
                Store::Config("cache.tail_ttl"),
            ),
            "Prompt cache",
        ),
        Applies::NextContext,
    ),
    applies(
        with_detail(
            row(
                "agent.narrate",
                S::Context,
                "Remind the model to say what it is doing",
                Control::Toggle {
                    on: V::Str("on"),
                    off: V::Str("off"),
                },
                Store::Config("agent.narrate"),
            ),
            NARRATE_HELP,
        ),
        Applies::Now,
    ),
    applies(
        with_default(
            with_detail(
                row(
                    "agent.max_steps",
                    S::Context,
                    "Most steps for one message",
                    Control::Number {
                        unit: "",
                        min: 10,
                        max: 1000,
                    },
                    Store::Config("agent.max_steps"),
                ),
                MAX_STEPS_HELP,
            ),
            V::Int(200),
        ),
        Applies::Now,
    ),
    // Advanced
    applies(
        apps_only(with_detail(
            row(
                "advanced.renderer",
                S::Advanced,
                "Renderer",
                Control::Picker(&[
                    c(V::Str("auto"), "Automatic"),
                    c(V::Str("opengl"), "OpenGL"),
                    c(V::Str("wgpu"), "wgpu"),
                ]),
                Store::Config("app.renderer"),
            ),
            "Takes effect when LOW restarts.",
        )),
        Applies::Restart,
    ),
    row(
        "advanced.files",
        S::Advanced,
        "Files",
        Control::Actions,
        Store::None,
    ),
    row(
        "advanced.engine",
        S::Advanced,
        "Engine",
        Control::Actions,
        Store::None,
    ),
    row(
        "anthropic.fallbacks",
        S::Advanced,
        "Fall back to another Claude model after a refusal",
        Control::Toggle {
            on: V::Str("default"),
            off: V::Str("off"),
        },
        Store::Config("anthropic.fallbacks"),
    ),
    row(
        "advanced.diagnostics",
        S::Advanced,
        "Diagnostics",
        Control::Actions,
        Store::None,
    ),
    row(
        "advanced.setup",
        S::Advanced,
        "Setup",
        Control::Actions,
        Store::None,
    ),
    // Sub-agents at once on a local model: shown, never typed (the rest of the group is
    // the terminal's rows, `terminal::ROWS_TERMINAL`).
    in_group(
        with_detail(
            row(
                "agents.local_parallel",
                S::Advanced,
                "On this computer",
                Control::Fact,
                Store::None,
            ),
            LOCAL_AGENTS_HELP,
        ),
        words::SUB_AGENTS,
    ),
    // About
    row(
        "about.version",
        S::About,
        "Version",
        Control::Fact,
        Store::None,
    ),
    row(
        "about.updates",
        S::About,
        "Check for updates",
        Control::Actions,
        Store::None,
    ),
    row(
        "about.license",
        S::About,
        LICENSE,
        Control::Fact,
        Store::None,
    ),
    row(
        "about.links",
        S::About,
        "Documentation, Source, Report a problem",
        Control::Actions,
        Store::None,
    ),
    row(
        "about.privacy",
        S::About,
        PRIVACY,
        Control::Fact,
        Store::None,
    ),
    row(
        "about.licences",
        S::About,
        "Licences of bundled components",
        Control::Fact,
        Store::None,
    ),
];

/// Every row an app draws: [`ROWS`], then the rows of the terminal round the apps took
/// (`terminal::ROWS_TERMINAL` but for `Shows::Terminal`; owner decision Q2). The second
/// part is not in settings-rows.json.
pub fn app_rows() -> impl Iterator<Item = &'static Row> {
    ROWS.iter().chain(
        super::terminal::ROWS_TERMINAL
            .iter()
            .filter(|r| r.shows != Shows::Terminal),
    )
}

/// A row an app draws ([`app_rows`]) by its id.
pub fn app_row(id: &str) -> Option<&'static Row> {
    app_rows().find(|r| r.id == id)
}

/// A row of [`ROWS`] by its id.
pub fn row_by_id(id: &str) -> Option<&'static Row> {
    ROWS.iter().find(|r| r.id == id)
}

/// The rows of one section, in page order.
pub fn rows_in(section: Section) -> impl Iterator<Item = &'static Row> {
    ROWS.iter().filter(move |r| r.section == section)
}

/// Why "Check now" and "Check for updates" cannot run, when they cannot.
pub fn updates_reason(s: &Settings) -> Option<&'static str> {
    (!s.facts.releases).then_some(UPDATES_REASON)
}

/// The line under "Check for updates" after a click, and the release page to offer when a
/// newer version exists. `latest` is the newer of this version and the release's
/// (`low_core::update::check`), so `latest == current` means nothing newer. The apps' first
/// form of [`updates_view`], kept while a frontend still draws from it.
pub fn updates_line(s: &Settings) -> Option<(String, Option<String>)> {
    let v = updates_view(s)?;
    Some((v.line, v.whats_new))
}

/// The newer version the last check found, and its release page.
fn newer(s: &Settings) -> Option<(&UpdateInfo, &str)> {
    match s.updates.as_ref()? {
        Ok(
            info @ UpdateInfo {
                current,
                latest: Some(latest),
                ..
            },
        ) if latest != current => Some((info, latest.as_str())),
        _ => None,
    }
}

/// The version an update gets ready: the newer one the last check found.
pub fn update_version(s: &Settings) -> Option<&str> {
    newer(s).map(|(_, v)| v)
}

/// Whether LOW can put the newer version in place itself: the last check found one and
/// said so (`UpdateInfo::install`).
fn can_update(s: &Settings) -> bool {
    newer(s).is_some_and(|(i, _)| matches!(i.install, Some(InstallUpdate::Own { .. })))
}

/// What the update job is doing, from its progress note. The host's job says
/// "Downloading <file>", "Checking the download" and "Getting LOW <version> ready"
/// (`low_core::jobs`); `download`, `verify` and `stage` are taken too. Anything else is the
/// download.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateStep {
    Download,
    Verify,
    Stage,
}

impl UpdateStep {
    /// The step a [`low_types::JobEvent::Progress`] note names.
    pub fn of(note: &str) -> UpdateStep {
        let n = note.trim();
        if n == "verify" || n.starts_with("Checking") {
            UpdateStep::Verify
        } else if n == "stage" || n.starts_with("Getting") {
            UpdateStep::Stage
        } else {
            UpdateStep::Download
        }
    }
}

/// `12.4 MB`: bytes in megabytes of 1,000,000 with one decimal, as a download's progress
/// says them.
pub fn update_mb(n: u64) -> String {
    let tenths = (n + 50_000) / 100_000;
    format!("{}.{} MB", tenths / 10, tenths % 10)
}

/// What the "Check for updates" area shows, or nothing before a check: the line, a
/// quieter line under it, the progress, a command to copy, the button, Cancel and "What's
/// new" (drawn last). Every frontend says these words (docs/updates.md).
pub fn updates_view(s: &Settings) -> Option<UpdatesView> {
    let page = newer(s).and_then(|(i, _)| i.url.clone());
    let version = update_version(s).unwrap_or_default();
    let fill = |w: &str| words::fill(w, &[("version", version)]);
    let mut v = UpdatesView {
        line: String::new(),
        detail: None,
        progress: None,
        command: None,
        primary: None,
        cancel: false,
        whats_new: page,
    };
    match &s.update {
        UpdatePhase::Starting => {
            v.line = fill(words::UPDATE_DOWNLOADING);
            v.detail = Some(words::UPDATE_RESTARTS.into());
            v.progress = Some(None);
            v.cancel = true;
        }
        UpdatePhase::Running {
            done, total, note, ..
        } => {
            v.cancel = true;
            v.detail = Some(words::UPDATE_RESTARTS.into());
            match UpdateStep::of(note) {
                UpdateStep::Download if *total > 0 => {
                    v.line = words::fill(
                        words::UPDATE_DOWNLOADING_OF,
                        &[
                            ("version", version),
                            ("done", &update_mb((*done).min(*total))),
                            ("total", &update_mb(*total)),
                        ],
                    );
                    v.progress = Some(Some(((*done).min(*total) as f64 / *total as f64) as f32));
                }
                UpdateStep::Download => {
                    v.line = fill(words::UPDATE_DOWNLOADING);
                    v.progress = Some(None);
                }
                UpdateStep::Verify => {
                    v.line = words::UPDATE_VERIFYING.into();
                    v.progress = Some(None);
                }
                UpdateStep::Stage => {
                    v.line = fill(words::UPDATE_STAGING);
                    v.progress = Some(None);
                }
            }
        }
        UpdatePhase::Ready { version, command } => {
            let fill = |w: &str| words::fill(w, &[("version", version)]);
            match command {
                None => {
                    v.line = fill(words::UPDATE_READY);
                    v.detail = Some(words::UPDATE_ON_QUIT.into());
                    v.primary = Some(UpdateButton::Restart);
                }
                Some(c) => {
                    v.line = fill(words::UPDATE_RUN);
                    v.command = Some(c.clone());
                }
            }
        }
        UpdatePhase::Restarting => v.line = words::UPDATE_RESTARTING.into(),
        UpdatePhase::Failed(reason) => {
            v.line = words::fill(words::UPDATE_FAILED, &[("reason", reason)]);
            v.primary = can_update(s).then_some(UpdateButton::TryAgain);
        }
        UpdatePhase::Idle if s.checking_updates => {
            v.line = words::CHECKING.into();
            v.whats_new = None;
        }
        UpdatePhase::Idle => match s.updates.as_ref()? {
            Err(e) => v.line = words::fill(words::UPDATE_CHECK_FAILED, &[("reason", e)]),
            // No address: the button's reason says so.
            Ok(UpdateInfo { latest: None, .. }) => return None,
            Ok(UpdateInfo {
                current,
                install,
                latest: Some(latest),
                ..
            }) if latest != current => {
                v.line = fill(words::UPDATE_AVAILABLE);
                match install {
                    Some(InstallUpdate::Own { asks_password, .. }) => {
                        let mut detail = words::UPDATE_RESTARTS.to_string();
                        if *asks_password {
                            detail = format!("{detail} {}", words::UPDATE_PASSWORD);
                        }
                        v.detail = Some(detail);
                        v.primary = Some(UpdateButton::Update);
                    }
                    Some(InstallUpdate::Other { why, command, .. }) => {
                        v.detail = Some(why.clone()).filter(|w| !w.is_empty());
                        v.command = command.clone();
                    }
                    // An older host: the release page only.
                    None => {}
                }
            }
            Ok(UpdateInfo { current, .. }) => {
                v.line = words::fill(words::UPDATE_LATEST, &[("version", current)]);
            }
        },
    }
    Some(v)
}

/// While the update job runs, what it is doing and, once the download's size is known, how
/// far it is: ("Downloading LOW 0.3.0…", "12.4 MB of 41.0 MB"). For a narrow line where
/// [`UpdatesView::line`] says both at once (the terminal's bar).
pub fn update_progress(s: &Settings) -> Option<(String, Option<String>)> {
    let version = update_version(s).unwrap_or_default();
    let fill = |w: &str| words::fill(w, &[("version", version)]);
    match &s.update {
        UpdatePhase::Starting => Some((fill(words::UPDATE_DOWNLOADING), None)),
        UpdatePhase::Running {
            done, total, note, ..
        } => Some(match UpdateStep::of(note) {
            UpdateStep::Download => {
                let size = (*total > 0).then(|| {
                    format!(
                        "{} of {}",
                        update_mb((*done).min(*total)),
                        update_mb(*total)
                    )
                });
                (fill(words::UPDATE_DOWNLOADING), size)
            }
            UpdateStep::Verify => (words::UPDATE_VERIFYING.into(), None),
            UpdateStep::Stage => (fill(words::UPDATE_STAGING), None),
        }),
        _ => None,
    }
}

/// The command [`SettingsAction::CopyUpdateCommand`] copies: the one that finishes a
/// ready update, else the one that updates an installation LOW does not update itself.
pub fn update_command(s: &Settings) -> Option<String> {
    updates_view(s)?.command
}

/// An update is under way: from "Update" until it is ready or failed.
pub fn updating(s: &Settings) -> bool {
    matches!(
        s.update,
        UpdatePhase::Starting | UpdatePhase::Running { .. } | UpdatePhase::Restarting
    )
}

/// Something is working that a restart would cut off: a session starting, running,
/// queued or waiting on an approval or a question, a session opening, or a model
/// downloading. A ready update restarts LOW by itself only when nothing is.
pub fn anything_working(m: &AppModel) -> bool {
    use low_types::SessionStatus as St;
    m.statuses.values().any(|s| {
        matches!(
            s,
            St::Starting | St::Running | St::NeedsApproval | St::Asked | St::Queued
        )
    }) || m.starting.is_some()
        || m.models.active().next().is_some()
        || m.onboarding
            .local
            .download
            .as_ref()
            .is_some_and(|d| d.is_active())
}

/// Where an in-app update is: from "Update" to the restart that puts it in place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdatePhase {
    #[default]
    Idle,
    /// "Update" was clicked; the host job has not started yet.
    Starting,
    /// The host job runs: `done` of `total` bytes (0: not known yet), and what it is doing
    /// ([`UpdateStep::of`]).
    Running {
        job: JobId,
        done: u64,
        total: u64,
        note: String,
    },
    /// The update is ready and runs when LOW restarts. `command` is what the user runs to
    /// finish, when LOW cannot put it in place itself.
    Ready {
        version: String,
        command: Option<String>,
    },
    /// "Restart now" was clicked; LOW quits next.
    Restarting,
    /// The update failed, for "Try again".
    Failed(String),
}

/// What the "Check for updates" area shows: [`updates_view`].
#[derive(Clone, Debug, PartialEq)]
pub struct UpdatesView {
    /// The main line, e.g. "LOW 0.3.0 is available.".
    pub line: String,
    /// A second, quieter line.
    pub detail: Option<String>,
    /// A progress bar: `Some(None)` while the size is not known, `Some(Some(f))` with `f`
    /// from 0 to 1 once it is.
    pub progress: Option<Option<f32>>,
    /// A command to show with a "Copy" button.
    pub command: Option<String>,
    pub primary: Option<UpdateButton>,
    /// Offer "Cancel".
    pub cancel: bool,
    /// The release page, for "What's new".
    pub whats_new: Option<String>,
}

/// The main button of the "Check for updates" area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateButton {
    Update,
    Restart,
    TryAgain,
}

impl UpdateButton {
    /// Its words: "Update", "Restart now", "Try again".
    pub fn label(self) -> &'static str {
        match self {
            UpdateButton::Update => words::UPDATE,
            UpdateButton::Restart => words::RESTART_NOW,
            UpdateButton::TryAgain => words::TRY_AGAIN,
        }
    }

    /// What a click does.
    pub fn action(self) -> SettingsAction {
        match self {
            UpdateButton::Update | UpdateButton::TryAgain => SettingsAction::StartUpdate,
            UpdateButton::Restart => SettingsAction::RestartToUpdate,
        }
    }
}

/// The toast after LOW restarted into an update, or failed to: "Updated to LOW 0.3.0.",
/// or why not.
pub fn updated_words(r: &UpdateResult) -> (Level, String) {
    match &r.error {
        None => (
            Level::Info,
            words::fill(words::UPDATED, &[("version", &r.to)]),
        ),
        Some(e) if r.to != r.from => (
            Level::Error,
            words::fill(
                words::UPDATE_NOT_FINISHED,
                &[("version", &r.to), ("reason", e)],
            ),
        ),
        Some(e) => (
            Level::Error,
            words::fill(words::UPDATE_NOT_FINISHED_PLAIN, &[("reason", e)]),
        ),
    }
}

// ---------------------------------------------------------------------------------------
// The renderer (Advanced › Renderer)
// ---------------------------------------------------------------------------------------

/// What the egui app draws with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// OpenGL, through `glow`.
    Glow,
    Wgpu,
}

impl Backend {
    /// The name `LOW_RENDERER` and the self-test report use: `glow` or `wgpu`.
    pub fn name(self) -> &'static str {
        match self {
            Backend::Glow => "glow",
            Backend::Wgpu => "wgpu",
        }
    }
}

/// What a build of the egui app can draw with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderPlatform {
    /// wgpu (Metal) by default, OpenGL on request.
    MacOs,
    /// OpenGL by default, wgpu on request.
    Windows,
    /// OpenGL only: the build has no wgpu.
    Other,
}

impl RenderPlatform {
    /// The platform this build is for.
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            RenderPlatform::MacOs
        } else if cfg!(windows) {
            RenderPlatform::Windows
        } else {
            RenderPlatform::Other
        }
    }
}

/// The renderer the egui app starts with (`docs/config.md`, `[app] renderer`):
/// `LOW_RENDERER` (`glow` or `wgpu`) wins over `configured` (`"auto"`, `"opengl"` or
/// `"wgpu"`). Automatic is wgpu (Metal) on macOS and OpenGL elsewhere; a build without wgpu
/// takes `wgpu` as Automatic. Any other value is Automatic too.
pub fn choose_renderer(env: Option<&str>, configured: &str, platform: RenderPlatform) -> Backend {
    let has_wgpu = platform != RenderPlatform::Other;
    let auto = match platform {
        RenderPlatform::MacOs => Backend::Wgpu,
        RenderPlatform::Windows | RenderPlatform::Other => Backend::Glow,
    };
    let want = match env.map(str::trim) {
        Some("glow") => Some(Backend::Glow),
        Some("wgpu") => Some(Backend::Wgpu),
        _ => match configured.trim() {
            "opengl" => Some(Backend::Glow),
            "wgpu" => Some(Backend::Wgpu),
            _ => None,
        },
    };
    match want {
        Some(Backend::Wgpu) if !has_wgpu => auto,
        Some(b) => b,
        None => auto,
    }
}

/// Why a row cannot be changed, when it cannot.
pub fn unavailable_reason(row: &Row) -> Option<String> {
    match row.store {
        Store::Unavailable(name) => Some(format!(
            "{name} is not in config.toml yet, so this cannot be changed here."
        )),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------
// Layers and scope (plan-tui-settings 2.7)
// ---------------------------------------------------------------------------------------

/// Whether a project's settings files may hold `key`, a dotted key of config.toml. It
/// mirrors `low_core::config::project` (a test there keeps the two the same): the default
/// model and effort, `[permissions]`, `[context]`, `[memory]`, `[anthropic]`, an MCP
/// server's table and `[hooks]`.
pub fn project_may_set(key: &str) -> bool {
    let mut parts = key.split('.');
    let first = parts.next().unwrap_or_default();
    match first {
        "default_model" | "default_effort" => parts.next().is_none(),
        "permissions" | "context" | "memory" | "anthropic" | "hooks" => parts.next().is_some(),
        "mcp" => parts.next() == Some("servers") && parts.next().is_some(),
        _ => false,
    }
}

/// Why a row cannot be written to a project's file: shown once in the foot.
pub const PROJECT_HOLDS: &str = "A project's settings hold only the default model and effort, \
     permissions, context, memory, the Claude fallback, MCP servers and hooks.";

/// Providers' intro, naming where keys are really kept (`[secrets] store`).
pub fn providers_intro(file_store: bool) -> &'static str {
    if file_store {
        "Where models come from. Keys are kept in credentials.toml, readable only by you, or \
         read from your environment, never in config.toml."
    } else {
        "Where models come from. Keys are kept in the system keychain or read from your \
         environment, never from config.toml."
    }
}

/// The line under a key's field, naming the store that will be used.
pub fn key_help(file_store: bool) -> &'static str {
    if file_store {
        "Stored in credentials.toml, readable only by you. Never written to config.toml."
    } else {
        "Stored in the system keychain. Never written to config.toml."
    }
}

/// Which file Settings writes to (the header's scope chip). LOW never writes a project's
/// shared `.low/settings.toml` (owner decision Q5): [`Scope::Project`] names that layer
/// where a value comes from, and is never the scope of a write.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Scope {
    /// config.toml (and ui.toml for the theme and "Show reasoning").
    #[default]
    User,
    /// `<project>/.low/settings.toml`, kept with the repository: read-only here.
    Project,
    /// `<project>/.low/settings.local.toml`, this computer's own, not for committing.
    ProjectLocal,
}

impl Scope {
    /// The header's chip: "your settings", "this project", "this project, only you".
    pub fn words(self) -> &'static str {
        match self {
            Scope::User => "your settings",
            Scope::Project => "this project",
            Scope::ProjectLocal => "this project, only you",
        }
    }

    /// Settings may write to it.
    pub fn writable(self) -> bool {
        self != Scope::Project
    }
}

/// One of a project's settings files, as written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layer {
    /// [`Scope::Project`] or [`Scope::ProjectLocal`].
    pub scope: Scope,
    /// The file's full path.
    pub file: String,
    /// What the file sets, as JSON (nothing filled in).
    pub values: Value,
    /// The folder is trusted, so LOW reads the file.
    pub trusted: bool,
    /// Why the file does not parse.
    pub error: Option<String>,
}

/// Where each value comes from (plan-tui-settings 2.7), lowest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layers {
    /// `Config::default()` as JSON.
    pub defaults: Value,
    /// config.toml's own keys, as written (nothing filled in).
    pub user: Value,
    /// The project's files that exist: `.low/settings.toml`, then `.low/settings.local.toml`.
    pub project: Vec<Layer>,
    /// Values the command line set for this run, by key: (`default_model`, `--model`).
    pub flags: Vec<(String, String)>,
    /// The folder of the project Settings is open in, as a full path; `None` outside a
    /// project (then only [`Scope::User`] can be chosen).
    pub folder: Option<String>,
}

impl Layers {
    /// The layer of `scope`, when its file exists.
    pub fn layer(&self, scope: Scope) -> Option<&Layer> {
        self.project.iter().find(|l| l.scope == scope)
    }

    fn layer_mut(&mut self, scope: Scope) -> &mut Layer {
        if let Some(i) = self.project.iter().position(|l| l.scope == scope) {
            return &mut self.project[i];
        }
        self.project.push(Layer {
            scope,
            values: Value::Object(Map::new()),
            ..Layer::default()
        });
        self.project.sort_by_key(|l| l.scope);
        self.project
            .iter_mut()
            .find(|l| l.scope == scope)
            .expect("just added")
    }

    /// Where the value of `key` in effect comes from, highest first: a flag, this
    /// project only for you, this project, config.toml; `None` for the default. A
    /// project's file counts only in a trusted folder.
    pub fn source(&self, key: &str) -> Option<Scope> {
        for l in self.project.iter().rev() {
            if l.trusted && lookup(&l.values, key).is_some() {
                return Some(l.scope);
            }
        }
        lookup(&self.user, key).is_some().then_some(Scope::User)
    }

    /// The flag that sets `key` for this run (`--model`).
    pub fn flag(&self, key: &str) -> Option<&str> {
        self.flags
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, f)| f.as_str())
    }
}

// ---------------------------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------------------------

/// Words of letters and digits, in lower case.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Whether every word of `query` starts a word of `text`, ignoring case: "mem" finds
/// "Low-memory mode" and "text size" finds "Text size". An empty query matches nothing.
pub fn matches(text: &str, query: &str) -> bool {
    let terms = words(query);
    if terms.is_empty() {
        return false;
    }
    let words = words(text);
    terms
        .iter()
        .all(|t| words.iter().any(|w| w.starts_with(t.as_str())))
}

/// What the search matches: the rows that take the `accent_soft` layer, and the sections
/// that keep their colour while every other one is `text_disabled`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchResult {
    /// A query stands.
    pub active: bool,
    pub rows: BTreeSet<String>,
    pub sections: HashSet<Section>,
}

impl SearchResult {
    pub fn dimmed(&self, section: Section) -> bool {
        self.active && !self.sections.contains(&section)
    }

    pub fn highlighted(&self, row: &str) -> bool {
        self.active && self.rows.contains(row)
    }
}

/// A row the palette opens: its section, and the row to highlight (6.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub section: Section,
    pub row: Option<String>,
}

// ---------------------------------------------------------------------------------------
// The keyboard map (7.1)
// ---------------------------------------------------------------------------------------

/// The keys of a group that have no action name, as 7.1 states them.
pub fn group_note(group: Group) -> Option<&'static str> {
    match group {
        Group::Composer => Some(
            "Enter sends; Shift+Enter, Alt+Enter or Ctrl+J adds a line; Up in an empty box \
             recalls; Tab accepts a completion.",
        ),
        _ => None,
    }
}

/// A family of chords (Mod+1 … Mod+9), shown as it is, without a capture field.
pub fn is_family(action: Action) -> bool {
    action == Action::GotoSession
}

/// A chord taken that another action uses: the field shows the error state, "Used by
/// {title}", with "Replace".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub action: Action,
    pub chord: Chord,
    pub used_by: Action,
}

/// Settings › Keybindings: the page's search and the chord waiting on a conflict. The
/// chords themselves are the app's [`Keymap`] (`AppModel::keymap`), so a change applies at
/// once, and each change is written to `[keys]` in config.toml
/// ([`SettingsEffect::SetKeys`]), which every frontend reads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keybindings {
    /// The search field of the page.
    pub query: String,
    pub conflict: Option<Conflict>,
}

impl Keybindings {
    /// The chord a capture field shows: the one in conflict while it waits, else the first
    /// in effect.
    pub fn shown(&self, keymap: &Keymap, action: Action) -> Option<Chord> {
        match self.conflict {
            Some(c) if c.action == action => Some(c.chord),
            _ => keymap.chord(action),
        }
    }

    /// The row differs from the default and has a Reset button.
    pub fn is_changed(&self, keymap: &Keymap, action: Action) -> bool {
        !keymap.is_default(action) || self.conflict.is_some_and(|c| c.action == action)
    }

    /// The actions of a group that the page's search matches, in the order of 7.1.
    pub fn visible(&self, keymap: &Keymap, group: Group) -> Vec<Action> {
        Action::ALL
            .iter()
            .copied()
            .filter(|a| a.group() == group)
            .filter(|a| {
                self.query.trim().is_empty() || {
                    let chords: Vec<String> =
                        keymap.chords(*a).iter().map(Chord::to_string).collect();
                    let text = format!("{} {} {}", a.title(), a.name(), chords.join(" "));
                    matches(&text, &self.query)
                }
            })
            .collect()
    }
}

/// A chord the capture field took for `action`; `None` when Backspace cleared it. A chord
/// another action uses waits as a conflict; any other takes effect at once.
fn capture(m: &mut AppModel, action: Action, chord: Option<Chord>) -> Vec<Effect> {
    let Some(chord) = chord else {
        m.settings.keybindings.conflict = None;
        let rest = m.keymap.chords(action).iter().skip(1).copied().collect();
        m.keymap.set(action, rest);
        return keys_changed(m, &[action]);
    };
    if let Some(used_by) = m.keymap.conflict(action, chord) {
        m.settings.keybindings.conflict = Some(Conflict {
            action,
            chord,
            used_by,
        });
        return Vec::new();
    }
    m.settings.keybindings.conflict = None;
    take(&mut m.keymap, action, chord);
    keys_changed(m, &[action])
}

/// "Replace": the action in conflict takes the chord, and the other loses it.
fn replace(m: &mut AppModel) -> Vec<Effect> {
    let Some(c) = m.settings.keybindings.conflict.take() else {
        return Vec::new();
    };
    let other: Vec<Chord> = m
        .keymap
        .chords(c.used_by)
        .iter()
        .copied()
        .filter(|x| *x != c.chord)
        .collect();
    m.keymap.set(c.used_by, other);
    take(&mut m.keymap, c.action, c.chord);
    keys_changed(m, &[c.used_by, c.action])
}

/// The chords of `actions` changed in the app's keymap: write each to `[keys]` (or take
/// it out, back on its default). Settings keeps `[keys]` as the keymap now has it, and the
/// table as it was, to put the keymap back if a write fails.
fn keys_changed(m: &mut AppModel, actions: &[Action]) -> Vec<Effect> {
    let table = keys_table(&m.keymap);
    actions
        .iter()
        .map(|&a| {
            m.settings.change("keys", table.clone());
            Effect::Settings(SettingsEffect::SetKeys {
                action: a.name().to_string(),
                chords: m.keymap.entry(a),
            })
        })
        .collect()
}

/// `[keys]` for a keymap: the actions off their defaults, by name.
fn keys_table(keymap: &Keymap) -> Value {
    serde_json::to_value(keymap.overrides()).unwrap_or_default()
}

/// Make `chord` the first of `action`'s chords.
fn take(keymap: &mut Keymap, action: Action, chord: Chord) {
    let mut chords: Vec<Chord> = keymap
        .chords(action)
        .iter()
        .copied()
        .filter(|c| *c != chord)
        .collect();
    if chords.is_empty() {
        chords.push(chord);
    } else {
        chords[0] = chord;
    }
    keymap.set(action, chords);
}

// ---------------------------------------------------------------------------------------
// What the pages show
// ---------------------------------------------------------------------------------------

/// Where a provider's key comes from. The key itself never reaches the model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyFrom {
    /// The environment variable named.
    Env(String),
    Keychain,
    /// `credentials.toml`.
    File,
    Missing,
}

/// One provider that takes a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRow {
    pub provider: String,
    pub from: KeyFrom,
    /// The last time its key was tested, by any LOW program (`<state>/providers.toml`).
    pub checked: Option<KeyChecked>,
}

/// A provider's last key test: when, whether the key worked, and how long it took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyChecked {
    /// Unix milliseconds.
    pub at_ms: i64,
    pub ok: bool,
    pub latency_ms: Option<u64>,
}

/// The words of a provider's last key test for its state line (plan-frontier 5.4):
/// "tested today, 420 ms", "tested 3 days ago", "the last test failed yesterday".
pub fn checked_words(c: &KeyChecked, now_ms: i64) -> String {
    let days = (now_ms - c.at_ms).max(0) / 86_400_000;
    let when = match days {
        0 => "today".to_string(),
        1 => "yesterday".to_string(),
        n => format!("{n} days ago"),
    };
    match (c.ok, c.latency_ms) {
        (true, Some(ms)) => format!("tested {when}, {ms} ms"),
        (true, None) => format!("tested {when}"),
        (false, _) => format!("the last test failed {when}"),
    }
}

/// An account of a provider that signs in (the ChatGPT plan), and where its tokens are
/// kept (`None`: there are none now). Never a token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountRow {
    pub provider: String,
    pub account: AccountInfo,
    pub stored: Option<KeyFrom>,
    /// The models that refused the plan's web search, as `refusals.toml` remembers them
    /// (`low_core::settings::search_refused`): the card says so ([`search_refused_line`]).
    pub search_refused: Vec<String>,
}

/// The open row of "Add another ChatGPT account": the name of its `[providers]` slot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountDraft {
    pub name: String,
    /// Why the name cannot be used, or why saving it failed.
    pub error: Option<String>,
    /// `providers.<name>.type` is being written; the sign-in follows.
    pub saving: bool,
}

/// What an account's row says under its status, until the next sign-in or sign-out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountNote {
    /// In `error` (a sign-in that failed); otherwise in `warning`.
    pub error: bool,
    pub text: String,
}

/// The last check of a key this run.
#[derive(Clone, Debug, PartialEq)]
pub enum KeyTest {
    Testing,
    Done { check: KeyCheck, message: String },
    Failed(String),
}

/// What Ollama or a custom server answered.
#[derive(Clone, Debug, PartialEq)]
pub enum Server {
    Probing,
    Reachable {
        models: Vec<String>,
        address: Option<String>,
    },
    Unreachable(String),
}

/// A provider's row on the Providers page.
#[derive(Clone, Debug, PartialEq)]
pub enum ProviderRow {
    /// An account of a provider that signs in: ChatGPT, or another slot of its type.
    Account {
        id: String,
        account: AccountInfo,
        stored: Option<KeyFrom>,
    },
    Keyed {
        id: String,
        from: KeyFrom,
    },
    /// Ollama, found running.
    LocalServer {
        address: String,
        models: usize,
    },
    Custom {
        id: String,
        address: String,
        /// `None` while it has not answered yet.
        reachable: Option<bool>,
    },
}

impl ProviderRow {
    pub fn id(&self) -> &str {
        match self {
            ProviderRow::Account { id, .. }
            | ProviderRow::Keyed { id, .. }
            | ProviderRow::Custom { id, .. } => id,
            ProviderRow::LocalServer { .. } => "ollama",
        }
    }

    /// The name shown.
    pub fn name(&self) -> String {
        provider_name(self.id())
    }
}

/// A provider as people know it.
pub fn provider_name(id: &str) -> String {
    match id {
        CHATGPT => "ChatGPT".into(),
        "anthropic" => "Anthropic".into(),
        "openai" => "OpenAI".into(),
        "openrouter" => "OpenRouter".into(),
        "venice" => "Venice".into(),
        "ollama" => "Ollama".into(),
        other => other.into(),
    }
}

/// The open row that takes a new key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyEdit {
    pub provider: String,
    /// Typed, never logged or shown back; dropped when saved or cancelled.
    pub draft: ApiKey,
    pub saving: bool,
    pub error: Option<String>,
}

/// The open "Add an OpenAI-compatible server" row, or a server being edited.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServerDraft {
    pub name: String,
    pub address: String,
    pub key: ApiKey,
    pub new: bool,
    pub saving: bool,
    pub error: Option<String>,
}

/// What Settings reads from the computer besides config.toml.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// `NO_COLOR` is set: the mono theme is used.
    pub no_color: bool,
    /// `HF_TOKEN` is set in the environment.
    pub hf_token: bool,
    /// Where the `low` command is, when it is on the `PATH`.
    pub low_command: Option<String>,
    /// The llama-server LOW would start.
    pub server_binary: Option<String>,
    pub total_ram_mib: Option<u64>,
    pub config_file: String,
    pub themes_dir: String,
    pub sessions_dir: String,
    pub logs_dir: String,
    pub models_dir: String,
    pub credentials_file: String,
    pub version: String,
    /// Projects whose folder is gone.
    pub missing: BTreeSet<ProjectId>,
    /// The OS sandbox's status as last checked (`Host::sandbox_status`).
    pub sandbox: Option<SandboxStatus>,
    /// LOW has a releases page to ask ("Check for updates" can run).
    pub releases: bool,
}

/// What a load reads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loaded {
    /// config.toml as the engine reads it, defaults filled in, as JSON.
    pub config: Value,
    /// Why config.toml does not parse.
    pub error: Option<String>,
    pub keys: Vec<KeyRow>,
    /// The accounts of providers that sign in.
    pub accounts: Vec<AccountRow>,
    /// The built-in themes, then the custom ones.
    pub themes: Vec<Theme>,
    /// The theme in effect.
    pub theme: String,
    pub show_thinking: bool,
    pub facts: Facts,
    /// Where each value comes from: the defaults, config.toml's own keys, the project's
    /// files. The apps leave it empty.
    pub layers: Layers,
}

/// A dialog that asks before a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Confirm {
    Trust(ProjectId),
    RemoveProject(ProjectId),
    ResetShortcuts,
}

/// The fields of the pages, other than the key.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Draft {
    /// A rule card's field, by its list's key (`permissions.allow`).
    Rule(String),
    MemoryFile,
    ServerName,
    ServerAddress,
    /// A project's new name.
    Rename,
}

/// A job Settings started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsJob {
    KeyTest(String),
    ServerList(String),
    SignIn(String),
    SignOut(String),
    /// The models of a signed-in plan, for "Default model".
    PlanModels(String),
    /// "Update": download the latest LOW and get it ready ([`low_types::JobSpec::Update`]).
    Update,
}

/// The toast after "Copy diagnostics".
pub const COPIED_DIAGNOSTICS: &str = "Copied the diagnostics";

/// The one line some rows show under their label (D2-11), the rest of their note behind
/// an `info` button.
pub const SHORT_NOTES: [(&str, &str); 2] = [
    ("app.default_view", "The rich view is the accessible one."),
    ("app.low_memory", "Leaves room for a local model."),
];

/// A note longer than this moves behind an `info` button, its first sentence shown.
pub const NOTE_MAX: usize = 100;

/// The line a row shows under its label, and the whole note when it is longer (D2-11):
/// the row's own short line, else the note when it is short, else its first sentence.
pub fn row_note(row: &Row) -> (Option<&'static str>, Option<&'static str>) {
    let Some(d) = row.detail else {
        return (None, None);
    };
    if let Some((_, short)) = SHORT_NOTES.iter().find(|(id, _)| *id == row.id) {
        return (Some(short), Some(d));
    }
    if d.len() <= NOTE_MAX {
        return (Some(d), None);
    }
    match d.find(". ") {
        Some(i) if i < NOTE_MAX => (Some(&d[..=i]), Some(d)),
        _ => (Some(d), None),
    }
}

/// The provider ids whose type is their id: a `[providers.<id>]` table for one of them
/// can be started with `type = "<id>"`.
pub const BUILT_IN_TYPES: [&str; 6] = [
    "anthropic",
    "openai",
    "openrouter",
    "venice",
    "chatgpt",
    "ollama",
];

/// A provider's state line before any test (plan-frontier 5.4).
pub const NEVER_TESTED: &str = "Never tested";

/// The state of the Settings route.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// The skills were asked for (General shows them).
    pub skills_asked: bool,
    pub section: Section,
    /// The search field's text.
    pub query: String,
    /// A row the palette opened: highlighted until the section or the query changes.
    pub revealed: Option<String>,
    pub loaded: bool,
    /// config.toml with every change made here applied: what the controls show.
    pub config: Value,
    /// Why config.toml does not parse, when it does not.
    pub parse_error: Option<String>,
    /// The last write that failed, for the banner at the top of the content.
    pub error: Option<String>,
    /// "Copy diagnostics" is making the report (it may run llama-server).
    pub diagnosing: bool,
    /// "Check again" on the sandbox's status runs.
    pub checking_sandbox: bool,
    /// "Check for updates" runs.
    pub checking_updates: bool,
    /// What the last "Check for updates" found, or why it could not.
    pub updates: Option<Result<UpdateInfo, String>>,
    /// Where an in-app update is.
    pub update: UpdatePhase,
    pub keys: Vec<KeyRow>,
    pub accounts: Vec<AccountRow>,
    /// Sign-ins waiting for the browser, by provider.
    pub sign_ins: BTreeMap<String, SignInWait>,
    pub signing_out: BTreeSet<String>,
    /// What the last sign-in or sign-out of an account said, by provider.
    pub account_notes: BTreeMap<String, AccountNote>,
    /// "Add another ChatGPT account" is open.
    pub account_draft: Option<AccountDraft>,
    pub themes: Vec<Theme>,
    /// The theme in effect.
    pub theme: String,
    pub show_thinking: bool,
    pub facts: Facts,
    /// Errors per row, by the row's id or list key (a rule that does not parse).
    pub row_errors: BTreeMap<String, String>,
    pub drafts: BTreeMap<Draft, String>,
    /// "Fixed" was chosen for the port and none is typed yet.
    pub port_fixed: bool,
    pub key_edit: Option<KeyEdit>,
    pub key_tests: BTreeMap<String, KeyTest>,
    /// Models a key check listed, by provider.
    pub cloud_models: BTreeMap<String, Vec<String>>,
    pub servers: BTreeMap<String, Server>,
    pub server_draft: Option<ServerDraft>,
    pub keybindings: Keybindings,
    /// The project being renamed.
    pub renaming: Option<ProjectId>,
    pub confirm: Option<Confirm>,
    /// The file changes are written to (the terminal's `s`); the apps stay on
    /// [`Scope::User`].
    pub scope: Scope,
    /// Where each value comes from (from `Loaded`, and `TerminalOutcome::Layers`).
    pub layers: Layers,
    /// What the server accepted for each key written since the last load.
    confirmed: BTreeMap<String, Value>,
    /// Writes on the way, per key.
    pending: BTreeMap<String, usize>,
    /// The theme and `show_thinking` before a `ui.toml` write, to put back if it fails.
    prefs_before: Option<(String, bool)>,
    jobs: HashMap<JobId, SettingsJob>,
    probed: bool,
}

/// The value at a dotted path of a JSON object.
pub fn lookup<'a>(config: &'a Value, key: &str) -> Option<&'a Value> {
    let mut at = config;
    for part in key.split('.') {
        at = at.get(part)?;
    }
    (!at.is_null()).then_some(at)
}

fn put(config: &mut Value, key: &str, value: Value) {
    if !config.is_object() {
        *config = Value::Object(Map::new());
    }
    let mut at = config;
    let parts: Vec<&str> = key.split('.').collect();
    for (i, part) in parts.iter().enumerate() {
        let Value::Object(map) = at else { return };
        if i + 1 == parts.len() {
            map.insert(part.to_string(), value);
            return;
        }
        at = map
            .entry(part.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if !at.is_object() {
            *at = Value::Object(Map::new());
        }
    }
}

impl Settings {
    /// The value of a config.toml key, with the changes made here.
    pub fn value(&self, key: &str) -> Option<&Value> {
        lookup(&self.config, key)
    }

    pub fn bool(&self, key: &str) -> bool {
        self.value(key).and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        self.value(key).and_then(Value::as_str)
    }

    pub fn int(&self, key: &str) -> Option<i64> {
        self.value(key)
            .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f.round() as i64)))
    }

    /// A list as the file in scope has it: config.toml's (with the changes made here) in
    /// your scope, else the project's own file's, which changes write back to whole.
    pub fn scope_list(&self, key: &str) -> Vec<String> {
        if self.scope == Scope::User {
            return self.list(key);
        }
        self.layers
            .layer(self.scope)
            .and_then(|l| lookup(&l.values, key))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn list(&self, key: &str) -> Vec<String> {
        self.value(key)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn draft(&self, field: &Draft) -> &str {
        self.drafts.get(field).map(String::as_str).unwrap_or("")
    }

    /// What a row's control shows.
    pub fn current(&self, row: &Row) -> Option<Value> {
        match row.store {
            Store::Config(key) => self
                .value(key)
                .cloned()
                .or_else(|| row.default.map(V::json)),
            Store::PrefsTheme => Some(Value::String(self.theme.clone())),
            Store::PrefsShowThinking => Some(Value::Bool(self.show_thinking)),
            Store::None | Store::Unavailable(_) => None,
        }
    }

    /// The index of a row's current choice.
    pub fn choice_index(&self, row: &Row) -> Option<usize> {
        let current = self.current(row).unwrap_or(Value::Null);
        row.choices().iter().position(|c| c.value.json() == current)
    }

    /// Whether a row's toggle is on.
    pub fn is_on(&self, row: &Row) -> bool {
        match row.control {
            Control::Toggle { on, .. } => self.current(row) == Some(on.json()),
            _ => false,
        }
    }

    /// Why a choice cannot be made. "Default" (effort) can always be: it takes the key out
    /// of config.toml ([`SettingsEffect::Unset`]). The network's Allowlist cannot where the
    /// sandbox cannot hold commands to LOW's proxy ([`allowlist_reason`]). Allow everything
    /// is the default mode only in config.toml: a project's file that sets it is refused.
    pub fn choice_reason(&self, row: &Row, choice: &Choice) -> Option<String> {
        self.choice_reason_on(Os::current(), row, choice)
    }

    /// [`Settings::choice_reason`] on `os`.
    pub fn choice_reason_on(&self, os: Os, row: &Row, choice: &Choice) -> Option<String> {
        if row.id == "permissions.default_mode"
            && choice.value == V::Str("allow-all")
            && self.scope != Scope::User
        {
            return Some(words::ALLOW_ALL_DEFAULT_USER_ONLY.to_string());
        }
        (row.id == "sandbox.network" && choice.value == V::Str(ALLOWLIST))
            .then(|| allowlist_reason(os, self.facts.sandbox.as_ref()))
            .flatten()
            .map(str::to_string)
    }

    /// [`sandbox_lines`] for the sandbox as last checked and the lists in config.toml.
    pub fn sandbox_lines(&self, os: Os) -> Vec<String> {
        sandbox_lines(
            os,
            self.facts.sandbox.as_ref(),
            self.list("sandbox.allow_sets").len(),
            self.list("sandbox.allow_domains").len(),
        )
    }

    /// Whether the allowlist's set `name` is on.
    pub fn set_is_on(&self, name: &str) -> bool {
        self.list("sandbox.allow_sets")
            .iter()
            .any(|n| n.eq_ignore_ascii_case(name))
    }

    /// `[rewind]`'s bounds in words, from config.toml or LOW's defaults (plan-windows-shell
    /// 2.4): shown under "Rewind covers commands".
    pub fn rewind_bounds(&self) -> String {
        let int = |key: &str, default: i64| self.int(key).unwrap_or(default).max(0) as u64;
        let ms = int("rewind.max_scan_ms", 1500);
        let secs = if ms % 1000 == 0 {
            format!("{}", ms / 1000)
        } else {
            format!("{:.1}", ms as f64 / 1000.0)
        };
        words::fill(
            words::REWIND_BOUNDS,
            &[
                (
                    "files",
                    &crate::format::count(int("rewind.max_files", 20_000)),
                ),
                ("secs", &secs),
                ("mb", &int("rewind.max_file_mb", 2).to_string()),
            ],
        )
    }

    /// Local models › Port is "Fixed": a port is set, or Fixed was chosen.
    pub fn port_is_fixed(&self) -> bool {
        self.port_fixed || self.int("local.port").is_some()
    }

    /// Why "Automatic" cannot be chosen for the port: it always can, `local.port` leaving
    /// config.toml.
    pub fn port_automatic_reason(&self) -> Option<&'static str> {
        None
    }

    /// The servers in `[providers]` that are not built in, by id.
    pub fn custom_servers(&self) -> Vec<String> {
        let Some(Value::Object(providers)) = self.value("providers") else {
            return Vec::new();
        };
        providers
            .iter()
            .filter(|(_, p)| {
                matches!(
                    p.get("type").and_then(Value::as_str),
                    Some("openai-compatible" | "llama-server")
                )
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The Providers card: those that take a key, Ollama when it answered, then the
    /// custom servers.
    pub fn providers(&self) -> Vec<ProviderRow> {
        let custom = self.custom_servers();
        let mut rows: Vec<ProviderRow> = self
            .accounts
            .iter()
            .map(|a| ProviderRow::Account {
                id: a.provider.clone(),
                account: a.account.clone(),
                stored: a.stored.clone(),
            })
            .collect();
        rows.extend(
            self.keys
                .iter()
                .filter(|k| !custom.contains(&k.provider))
                .map(|k| ProviderRow::Keyed {
                    id: k.provider.clone(),
                    from: k.from.clone(),
                }),
        );
        if let Some(Server::Reachable { models, address }) = self.servers.get("ollama") {
            let url = address
                .clone()
                .or_else(|| self.str("providers.ollama.base_url").map(str::to_string));
            rows.push(ProviderRow::LocalServer {
                address: url.map_or_else(|| OLLAMA_ADDRESS.to_string(), |u| host_and_port(&u)),
                models: models.len(),
            });
        }
        for id in custom {
            let address = self
                .str(&format!("providers.{id}.base_url"))
                .unwrap_or("")
                .to_string();
            let reachable = match self.servers.get(&id) {
                Some(Server::Reachable { .. }) => Some(true),
                Some(Server::Unreachable(_)) => Some(false),
                _ => None,
            };
            rows.push(ProviderRow::Custom {
                id,
                address,
                reachable,
            });
        }
        rows
    }

    /// The status line of a provider's row (6.4's table).
    /// A provider's last key test, from the key rows.
    pub fn last_check(&self, provider: &str) -> Option<&KeyChecked> {
        self.keys
            .iter()
            .find(|k| k.provider == provider)
            .and_then(|k| k.checked.as_ref())
    }

    pub fn status_line(&self, row: &ProviderRow) -> String {
        let tested = match self.key_tests.get(row.id()) {
            Some(KeyTest::Done {
                check: KeyCheck::Works,
                ..
            }) => " · last tested today",
            _ => "",
        };
        match row {
            ProviderRow::Account { id, account, .. } => {
                if self.sign_ins.contains_key(id) {
                    chatgpt::WAITING.into()
                } else if self.signing_out.contains(id) {
                    chatgpt::SIGNING_OUT.into()
                } else {
                    chatgpt::status(account)
                }
            }
            ProviderRow::Keyed { from, .. } => match from {
                KeyFrom::Keychain => format!("Key in the keychain{tested}"),
                KeyFrom::File => format!("Key in credentials.toml{tested}"),
                KeyFrom::Env(var) => format!("Key from {var} in your environment"),
                KeyFrom::Missing => "No key".into(),
            },
            ProviderRow::LocalServer { address, models } => format!(
                "{address} · running · {models} {}",
                if *models == 1 { "model" } else { "models" }
            ),
            ProviderRow::Custom {
                address, reachable, ..
            } => match reachable {
                Some(false) => format!("{address} · not reachable"),
                _ => address.clone(),
            },
        }
    }

    /// Whether a ChatGPT plan slot lets ChatGPT search the web (`[providers.<id>]
    /// web_search`, off by default).
    pub fn plan_search(&self, provider: &str) -> bool {
        self.bool(&format!("providers.{provider}.web_search"))
    }

    /// What the plan's card says of models that refused its web search, if any did.
    pub fn plan_search_refused(&self, provider: &str) -> Option<String> {
        let row = self.accounts.iter().find(|a| a.provider == provider)?;
        search_refused_line(&row.search_refused)
    }

    /// The models a provider leaves out of the pickers (`[providers.<id>] hide`).
    pub fn hidden_models(&self, provider: &str) -> Vec<String> {
        match self.value(&format!("providers.{provider}.hide")) {
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// A provider card's state line (plan-frontier 5.4) and whether it says the provider
    /// works (`Some(true)`), does not (`Some(false)`), or is not known: "Connected · tested
    /// today, 420 ms", "Not working · the last test failed yesterday", "Never tested", "No
    /// key". An account's is OpenAI's sentence, as its status line has it.
    /// `now_ms`: Unix milliseconds.
    pub fn provider_state(&self, row: &ProviderRow, now_ms: i64) -> (String, Option<bool>) {
        match row {
            ProviderRow::Account { account, .. } => (
                self.status_line(row),
                (account.state == SignInState::SignedIn && account.plan_usage).then_some(true),
            ),
            ProviderRow::Keyed {
                from: KeyFrom::Missing,
                ..
            } => ("No key".into(), None),
            ProviderRow::Keyed { id, .. } => {
                // A test of this run that worked is today's, before the host re-reads.
                let tested_now = matches!(
                    self.key_tests.get(id),
                    Some(KeyTest::Done {
                        check: KeyCheck::Works,
                        ..
                    })
                );
                match self.last_check(id) {
                    Some(c) if c.ok => (
                        format!("Connected · {}", checked_words(c, now_ms)),
                        Some(true),
                    ),
                    _ if tested_now => ("Connected · tested today".into(), Some(true)),
                    Some(c) => (
                        format!("Not working · {}", checked_words(c, now_ms)),
                        Some(false),
                    ),
                    None => (NEVER_TESTED.into(), None),
                }
            }
            ProviderRow::LocalServer { .. } => ("Running".into(), Some(true)),
            ProviderRow::Custom { reachable, .. } => match reachable {
                Some(true) => ("Answering".into(), Some(true)),
                Some(false) => ("Not reachable".into(), Some(false)),
                None => ("Not asked yet".into(), None),
            },
        }
    }

    /// A provider card's facts: where its key comes from (or its address) and, once the
    /// models to choose were read, how many it gives ("Key in the keychain · 14 models").
    pub fn provider_facts(&self, row: &ProviderRow, models: Option<usize>) -> String {
        let mut parts = Vec::new();
        match row {
            ProviderRow::Keyed { from, .. } => parts.push(match from {
                KeyFrom::Keychain => "Key in the keychain".to_string(),
                KeyFrom::File => "Key in credentials.toml".to_string(),
                KeyFrom::Env(var) => format!("Key from {var} in your environment"),
                KeyFrom::Missing => "Add a key to use its models".to_string(),
            }),
            ProviderRow::Account { .. } => {}
            ProviderRow::LocalServer { .. } | ProviderRow::Custom { .. } => {
                parts.push(self.status_line(row))
            }
        }
        // None listed says nothing: the key may be new, or its models not read yet.
        if let Some(n) = models.filter(|n| *n > 0) {
            parts.push(match n {
                1 => "1 model".to_string(),
                n => format!("{n} models"),
            });
        }
        parts.join(" · ")
    }

    /// The "Use your ChatGPT plan" card above the providers: shown while the built-in
    /// ChatGPT slot has never been signed in to (after that it is a row of its own).
    pub fn plan_card(&self) -> bool {
        !self.accounts.iter().any(|a| a.provider == CHATGPT)
    }

    /// The account of a provider that signs in, as the page knows it.
    pub fn account(&self, provider: &str) -> Option<&AccountInfo> {
        self.accounts
            .iter()
            .find(|a| a.provider == provider)
            .map(|a| &a.account)
    }

    /// Provider ids in use besides the built-in ones: `[providers]` and the accounts.
    pub fn taken_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = match self.value("providers") {
            Some(Value::Object(p)) => p.keys().cloned().collect(),
            _ => Vec::new(),
        };
        ids.extend(self.accounts.iter().map(|a| a.provider.clone()));
        ids.extend(self.keys.iter().map(|k| k.provider.clone()));
        ids
    }

    /// Why the typed name cannot be a new account's, if it cannot.
    pub fn account_name_problem(&self, name: &str) -> Option<String> {
        let taken = self.taken_ids();
        chatgpt::name_problem(name, taken.iter().map(String::as_str))
    }

    /// "Register again" is offered: the sign-in expired, was signed out, or failed.
    pub fn can_register_again(&self, provider: &str) -> bool {
        let state = self.account(provider).map(|a| a.state);
        matches!(state, Some(SignInState::Expired | SignInState::SignedOut))
            || self.account_notes.get(provider).is_some_and(|n| n.error)
    }

    /// The "Default model" picker's choices: the local models in config.toml, the models
    /// key checks listed, and those of the servers. The current default comes first when no
    /// group has it.
    pub fn model_choices(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut add = |m: String| {
            if !out.contains(&m) {
                out.push(m);
            }
        };
        if let Some(Value::Array(models)) = self.value("local.models") {
            for m in models {
                if let Some(id) = m.get("id").and_then(Value::as_str) {
                    add(format!("local/{id}"));
                }
            }
        }
        for (provider, models) in &self.cloud_models {
            for m in models {
                add(format!("{provider}/{m}"));
            }
        }
        for (provider, server) in &self.servers {
            if let Server::Reachable { models, .. } = server {
                for m in models {
                    add(format!("{provider}/{m}"));
                }
            }
        }
        if let Some(current) = self.str("default_model")
            && !out.iter().any(|m| m == current)
        {
            out.insert(0, current.to_string());
        }
        out
    }

    /// Settings › Default model's choices, by heading: the models to choose (`rows`,
    /// `models.list`) grouped as they say, then a signed-in plan missing from them with
    /// the models its own check listed, under the same heading. The current default comes
    /// first when no group has it. Each choice is `(id, name)`.
    pub fn default_model_groups(&self, rows: &[ModelRow]) -> Vec<(String, Vec<(String, String)>)> {
        let mut out: Vec<(String, Vec<(String, String)>)> =
            super::models::ModelsState::grouped(rows)
                .into_iter()
                .map(|(g, list)| {
                    let list = list
                        .iter()
                        .map(|r| (r.id.clone(), r.name.clone()))
                        .collect();
                    (g.to_string(), list)
                })
                .collect();
        for a in &self.accounts {
            if !chatgpt::plan_ready(&a.account) || rows.iter().any(|r| r.provider == a.provider) {
                continue;
            }
            if let Some(models) = self.cloud_models.get(&a.provider) {
                let list = models
                    .iter()
                    .map(|m| (format!("{}/{m}", a.provider), m.clone()))
                    .collect();
                out.push((plan_heading(a), list));
            }
        }
        if let Some(current) = self.str("default_model")
            && !out
                .iter()
                .any(|(_, l)| l.iter().any(|(id, _)| id == current))
        {
            let name = current.split_once('/').map_or(current, |(_, n)| n);
            out.insert(
                0,
                (
                    "Current".into(),
                    vec![(current.to_string(), name.to_string())],
                ),
            );
        }
        out
    }

    /// Signed-in ChatGPT plans whose models are neither among the models to choose nor
    /// listed by their own check: `(provider, heading)`. Known only once `rows` was read.
    pub fn plans_unread(&self, rows: &[ModelRow], rows_read: bool) -> Vec<(String, String)> {
        if !rows_read {
            return Vec::new();
        }
        self.accounts
            .iter()
            .filter(|a| chatgpt::plan_ready(&a.account))
            .filter(|a| !rows.iter().any(|r| r.provider == a.provider))
            .filter(|a| !self.cloud_models.contains_key(&a.provider))
            .map(|a| (a.provider.clone(), plan_heading(a)))
            .collect()
    }

    /// Every row search looks at: the table's, the providers', the shortcuts' and the
    /// projects'.
    pub fn search_rows(&self, projects: &[low_types::Project]) -> Vec<(String, Section, String)> {
        let mut rows: Vec<(String, Section, String)> = app_rows()
            .filter(|r| shown_on(r, Os::current()))
            .map(|r| (r.id.to_string(), r.section, r.words()))
            .collect();
        // Permissions › Allow everything, which is no row of the table.
        rows.push((
            "permissions.allow_all".into(),
            Section::Permissions,
            format!(
                "{} {}",
                crate::words::ALLOW_EVERYTHING,
                crate::words::FORGET_CONFIRMATIONS
            ),
        ));
        rows.extend(
            self.providers()
                .iter()
                .map(|p| (format!("provider.{}", p.id()), Section::Providers, p.name())),
        );
        rows.extend(Action::ALL.iter().map(|a| {
            (
                format!("shortcut.{}", a.name()),
                Section::Keybindings,
                a.title().to_string(),
            )
        }));
        rows.extend(projects.iter().map(|p| {
            (
                format!("project.{}", p.id.0),
                Section::Projects,
                p.name.clone(),
            )
        }));
        rows
    }

    /// What the search field matches now.
    pub fn search(&self, projects: &[low_types::Project]) -> SearchResult {
        if words(&self.query).is_empty() {
            return SearchResult::default();
        }
        let mut r = SearchResult {
            active: true,
            ..SearchResult::default()
        };
        for s in Section::ALL {
            if matches(s.title(), &self.query) {
                r.sections.insert(s);
            }
        }
        for (id, section, words) in self.search_rows(projects) {
            if matches(&words, &self.query) {
                r.rows.insert(id);
                r.sections.insert(section);
            }
        }
        r
    }

    /// Whether a row takes the highlight: it matches the search, or the palette opened it.
    pub fn highlighted(&self, search: &SearchResult, row: &str) -> bool {
        search.highlighted(row) || self.revealed.as_deref() == Some(row)
    }

    /// Take over the update another Settings follows: its phase, the check it came from and
    /// its job, whose events then come here (the terminal's settings area opened again
    /// while an update downloads).
    pub fn carry_update(&mut self, from: &Settings) {
        self.update = from.update.clone();
        self.updates = from.updates.clone();
        for (id, job) in &from.jobs {
            if *job == SettingsJob::Update {
                self.jobs.insert(*id, job.clone());
            }
        }
    }

    /// The writes on the way.
    pub fn pending(&self) -> usize {
        self.pending.values().sum()
    }

    /// A write of `key` is on the way.
    pub fn pending_on(&self, key: &str) -> bool {
        self.pending.contains_key(key)
    }

    /// Change a key here, remembering the value to go back to if the write fails.
    fn change(&mut self, key: &str, value: Value) {
        if !self.confirmed.contains_key(key) {
            let before = self.value(key).cloned().unwrap_or(Value::Null);
            self.confirmed.insert(key.to_string(), before);
        }
        put(&mut self.config, key, value);
        *self.pending.entry(key.to_string()).or_default() += 1;
        self.error = None;
    }
}

/// Where Ollama answers unless its provider says otherwise.
pub const OLLAMA_ADDRESS: &str = "127.0.0.1:11434";

/// `http://127.0.0.1:11434/v1` as a row shows it: `127.0.0.1:11434`.
pub fn host_and_port(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split('/').next().unwrap_or(rest).to_string()
}

// ---------------------------------------------------------------------------------------
// Actions, effects and outcomes
// ---------------------------------------------------------------------------------------

/// What the user did in Settings.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsAction {
    /// Settings opened: read everything, and show a section (with a row highlighted, from
    /// the palette).
    Open(Option<Target>),
    /// "Back to sessions", or Esc.
    Back,
    Section(Section),
    Search(String),
    /// Set a key of config.toml.
    Set {
        key: String,
        value: Value,
    },
    /// Appearance › Theme.
    Theme(String),
    /// Appearance › Show reasoning.
    ShowThinking(bool),
    /// The file changes are written to. [`Scope::Project`] is never taken: LOW does not
    /// write a project's shared settings (owner decision Q5).
    Scope(Scope),
    DismissError,
    /// A field's text changed.
    Draft(Draft, String),
    // Providers
    /// "Add key", "Replace": open the row for a new key.
    EditKey(String),
    KeyDraft(ApiKey),
    CancelKey,
    /// "Save and test".
    SaveKey,
    TestKey(String),
    RemoveKey(String),
    /// Ask Ollama and the custom servers for their models (once, when Providers shows).
    Probe,
    /// "Refresh", "Retry".
    ListModels(String),
    AddServer,
    EditServer(String),
    ServerKey(ApiKey),
    SaveServer,
    CancelServer,
    /// "Remove" on a custom server: its `[providers.<id>]` table leaves config.toml
    /// (`settings.unset`), and its key goes too when one is stored.
    RemoveServer(String),
    /// "Continue with ChatGPT", "Enable ChatGPT plan usage" (`consent`), "Register again"
    /// (`fresh`).
    SignIn {
        provider: String,
        consent: bool,
        fresh: bool,
    },
    CancelSignIn(String),
    /// "Open the page again".
    OpenSignInAgain(String),
    SignOut(String),
    /// "Manage usage": ChatGPT's usage settings.
    ManageUsage,
    /// One of About's links (Documentation, Source, Report a problem): open it.
    OpenLink(String),
    /// "Add another ChatGPT account": open the row that takes its name.
    AddAccount,
    AccountName(String),
    /// "Save and sign in": `providers.<name>.type = "chatgpt"`, then sign in to it.
    SaveAccount,
    CancelAccount,
    // Lists
    AddRule(String),
    RemoveRule {
        list: String,
        rule: String,
    },
    AddFolder,
    RemoveFolder(String),
    AddMemoryFile,
    RemoveMemoryFile(String),
    /// Local models › Port: "Automatic" or "Fixed".
    PortFixed(bool),
    /// "Locate…" the llama-server program.
    LocateServer,
    // Keybindings
    ShortcutSearch(String),
    /// The capture field took a chord (`None`: Backspace cleared it).
    Capture {
        action: Action,
        chord: Option<Chord>,
    },
    /// "Replace" on a conflict.
    ReplaceShortcut,
    /// Esc on a conflict: both actions keep their chords, nothing is written.
    CancelConflict,
    ResetShortcut(Action),
    /// "Reset all…": asks first.
    ResetAllShortcuts,
    // Projects
    Trusted(ProjectId, bool),
    Pinned(ProjectId, bool),
    Rename(ProjectId),
    FinishRename,
    CancelRename,
    RemoveProject(ProjectId),
    AddProject,
    /// Show a file or folder in the file manager.
    Reveal(PathBuf),
    /// The dialog's confirming button.
    Confirm,
    /// The dialog's cancel button.
    CancelConfirm,
    /// Advanced › Setup, "Run setup again": onboarding at Welcome.
    RunSetupAgain,
    /// Advanced › Diagnostics, "Copy diagnostics": what `low doctor` prints, to the
    /// clipboard.
    CopyDiagnostics,
    /// "Make default" on a model (the model manager): `default_model` is written, and a
    /// toast says so, offering the model to the session on screen when it uses another.
    MakeDefault(String),
    /// The toast's "Use in this session": switch the session on screen to the model, in
    /// place (`Op::SetModel`).
    UseModel(String),
    /// "Retry" under Default model: read a signed-in ChatGPT plan's models again, which
    /// could not be read.
    RetryPlanModels(String),
    /// The ChatGPT plan card's "Let ChatGPT search the web": `[providers.<id>]
    /// web_search` (a built-in slot gets its `type` first, as for `hide`).
    PlanSearch {
        provider: String,
        on: bool,
    },
    /// A provider's "Models" menu: show `model` in the pickers or not
    /// (`[providers.<id>] hide`; plan-frontier 5.4).
    HideModel {
        provider: String,
        model: String,
        hidden: bool,
    },
    /// General shows the skills: read them, once (F5-04).
    LoadSkills,
    /// A skill's toggle (`[skills] disabled`).
    Skill {
        name: String,
        on: bool,
    },
    /// Permissions › Sandbox, "Check again": run the sandbox's probes.
    CheckSandbox,
    /// About, "Check for updates": one request to LOW's releases page.
    CheckUpdates,
    /// "Update": download the latest LOW and get it ready.
    StartUpdate,
    /// "Cancel" while the update downloads.
    CancelUpdate,
    /// "Restart now": quit, put the update in place and open LOW again.
    RestartToUpdate,
    /// "Copy" beside the command that finishes the update.
    CopyUpdateCommand,
    /// How the update before this start went (`hello.update`), for the toast.
    Updated(UpdateResult),
}

/// The toast's button that switches the session on screen to the new default.
pub const USE_IN_THIS_SESSION: &str = "Use in this session";

/// What "Default model" says of a signed-in plan whose models could not be read.
pub fn plan_unread(heading: &str) -> String {
    format!("The models of {heading} could not be read.")
}

/// Work Settings asks of the frontend.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsEffect {
    /// Read config.toml, the keys, the themes and the facts; answered with `Loaded`.
    Load,
    /// Read where each provider's key comes from; answered with `Keys`.
    LoadKeys,
    /// Make `low doctor`'s report (`low_core::diagnostics::report`), answered with
    /// `Diagnostics`.
    Diagnostics,
    /// Write a key of config.toml in place and reload the host's configuration.
    Set {
        key: String,
        value: Value,
    },
    /// Take a key of config.toml out, or a whole table, keeping comments and layout, and
    /// reload the host's configuration: "Default" effort, "Automatic" port, a custom
    /// server removed.
    Unset(String),
    /// [`SettingsEffect::Set`] in a project's file of this computer
    /// (`.low/settings.local.toml`), made when missing; answered with `SavedIn`.
    SetIn {
        scope: Scope,
        key: String,
        value: Value,
    },
    /// [`SettingsEffect::Unset`] in a project's file of this computer; answered with
    /// `SavedIn`.
    UnsetIn {
        scope: Scope,
        key: String,
    },
    /// Give an action of the keyboard map these chords in `[keys]` (`[]`: none), or back to
    /// its default (`None`), and reload the host's configuration.
    SetKeys {
        action: String,
        chords: Option<Vec<String>>,
    },
    /// Write `ui.toml`.
    Prefs {
        theme: Option<String>,
        show_thinking: Option<bool>,
    },
    SaveKey {
        provider: String,
        key: ApiKey,
    },
    RemoveKey(String),
    /// Check the key the host finds for a provider (a host job).
    TestKey(String),
    /// Ask a provider for its models (a host job).
    ListModels(String),
    /// Read who is signed in to the providers that sign in; answered with `Accounts`.
    LoadAccounts,
    /// Sign in to a provider in the browser (a host job).
    SignIn {
        provider: String,
        consent: bool,
        fresh: bool,
    },
    /// Sign out of a provider (a host job).
    SignOut(String),
    /// The models of a signed-in plan (a host job), for "Default model".
    PlanModels(String),
    /// `[providers.<name>]` with `type` (when new) and `base_url`, and its key if typed.
    SaveServer {
        name: String,
        address: String,
        key: Option<ApiKey>,
        new: bool,
    },
    /// Read a permission rule as the engine does; answered at once.
    CheckRule {
        list: String,
        rule: String,
    },
    /// The folder chooser, for `permissions.add_dirs`.
    PickFolder,
    /// The file chooser, for the llama-server program.
    PickProgram,
    /// The folder chooser, then add the folder as a project.
    AddProject,
    UpdateProject {
        id: ProjectId,
        flags: ProjectFlags,
    },
    RemoveProject(ProjectId),
    Reveal(PathBuf),
    /// `Host::sandbox_check`; answered with `Sandbox`.
    CheckSandbox,
    /// `Host::check_updates`; answered with `Updates`.
    CheckUpdates,
    /// Start the update job (`JobSpec::Update`); answered with `JobStarted` or
    /// `JobFailed` for [`SettingsJob::Update`].
    StartUpdate,
    /// `Host::restart_after_update`, then quit so that the update is put in place.
    Restart,
}

/// What came of a [`SettingsEffect`].
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsOutcome {
    Loaded(Box<Loaded>),
    /// A config.toml write.
    Saved {
        key: String,
        value: Value,
        result: Result<(), String>,
    },
    /// A write to a project's file (`SetIn`, `UnsetIn`). On success `layers` is the
    /// project's files as they are now.
    SavedIn {
        scope: Scope,
        key: String,
        result: Result<Layers, String>,
    },
    /// A `ui.toml` write.
    Prefs(Result<(), String>),
    KeySaved {
        provider: String,
        result: Result<(), String>,
    },
    KeyRemoved {
        provider: String,
        result: Result<(), String>,
    },
    /// The keys as they are now.
    Keys(Vec<KeyRow>),
    /// The accounts as they are now.
    Accounts(Vec<AccountRow>),
    JobStarted {
        id: JobId,
        job: SettingsJob,
    },
    JobFailed {
        job: SettingsJob,
        error: String,
    },
    /// The server's table was written; `config` is config.toml as it is now.
    ServerSaved {
        name: String,
        result: Result<Value, String>,
    },
    RuleChecked {
        list: String,
        rule: String,
        result: Result<(), String>,
    },
    FolderPicked(Option<PathBuf>),
    ProgramPicked(Option<PathBuf>),
    /// `low doctor`'s report, for the clipboard.
    Diagnostics(String),
    /// A project change or removal failed.
    ProjectFailed(String),
    /// The sandbox's status after a check.
    Sandbox(SandboxStatus),
    /// What a check for updates found.
    Updates(Result<UpdateInfo, String>),
}

fn fx(e: SettingsEffect) -> Vec<Effect> {
    vec![Effect::Settings(e)]
}

/// Leaving Settings: a key typed and not saved is dropped, not kept in memory.
fn drop_drafts(s: &mut Settings) {
    s.key_edit = None;
    s.account_draft = None;
    s.server_draft = None;
    s.renaming = None;
    s.confirm = None;
}

/// Apply a Settings action.
pub(crate) fn reduce(m: &mut AppModel, a: SettingsAction) -> Vec<Effect> {
    use SettingsAction as A;
    let s = &mut m.settings;
    match a {
        A::Open(target) => {
            if matches!(m.route, Route::Onboarding(_)) {
                return Vec::new();
            }
            let section = target.as_ref().map_or(s.section, |t| t.section);
            m.route = Route::Settings(section);
            m.layout.drawer = None;
            open(m, target)
        }
        A::Back => {
            drop_drafts(s);
            m.route = Route::Workspace;
            Vec::new()
        }
        A::Section(section) => {
            if section != s.section {
                s.revealed = None;
            }
            s.section = section;
            if matches!(m.route, Route::Settings(_)) {
                m.route = Route::Settings(section);
            }
            if section == Section::Mcp {
                return super::mcp::reduce(m, super::mcp::McpAction::Load);
            }
            let s = &mut m.settings;
            if section == Section::Providers {
                probe(s)
            } else {
                Vec::new()
            }
        }
        A::Search(q) => {
            if q != s.query {
                s.revealed = None;
            }
            s.query = q;
            Vec::new()
        }
        A::Set { key, value } => set(m, key, value),
        A::Theme(name) => {
            if name == s.theme {
                return Vec::new();
            }
            s.prefs_before
                .get_or_insert((s.theme.clone(), s.show_thinking));
            s.theme = name.clone();
            s.error = None;
            fx(SettingsEffect::Prefs {
                theme: Some(name),
                show_thinking: None,
            })
        }
        A::ShowThinking(on) => {
            s.prefs_before
                .get_or_insert((s.theme.clone(), s.show_thinking));
            s.show_thinking = on;
            s.error = None;
            fx(SettingsEffect::Prefs {
                theme: None,
                show_thinking: Some(on),
            })
        }
        A::Scope(scope) => {
            if scope.writable() && (scope == Scope::User || s.layers.folder.is_some()) {
                s.scope = scope;
            }
            Vec::new()
        }
        A::DismissError => {
            s.error = None;
            Vec::new()
        }
        A::CancelConflict => {
            s.keybindings.conflict = None;
            Vec::new()
        }
        A::Draft(field, text) => {
            if let Draft::Rule(list) = &field {
                s.row_errors.remove(list);
            }
            if matches!(field, Draft::ServerName | Draft::ServerAddress)
                && let Some(d) = &mut s.server_draft
            {
                match field {
                    Draft::ServerName => d.name = text,
                    _ => d.address = text,
                }
                d.error = None;
                return Vec::new();
            }
            s.drafts.insert(field, text);
            Vec::new()
        }
        A::EditKey(provider) => {
            s.key_edit = Some(KeyEdit {
                provider,
                ..KeyEdit::default()
            });
            Vec::new()
        }
        A::KeyDraft(key) => {
            if let Some(e) = &mut s.key_edit {
                e.draft = key;
                e.error = None;
            }
            Vec::new()
        }
        A::CancelKey => {
            s.key_edit = None;
            Vec::new()
        }
        A::SaveKey => {
            let Some(e) = &mut s.key_edit else {
                return Vec::new();
            };
            if e.draft.is_blank() || e.saving {
                return Vec::new();
            }
            e.saving = true;
            e.error = None;
            fx(SettingsEffect::SaveKey {
                provider: e.provider.clone(),
                key: ApiKey::new(e.draft.trimmed()),
            })
        }
        A::TestKey(provider) => {
            s.key_tests.insert(provider.clone(), KeyTest::Testing);
            fx(SettingsEffect::TestKey(provider))
        }
        A::RemoveKey(provider) => {
            s.error = None;
            fx(SettingsEffect::RemoveKey(provider))
        }
        A::Probe => probe(s),
        A::SignIn {
            provider,
            consent,
            fresh,
        } => {
            if s.sign_ins.contains_key(&provider) || s.signing_out.contains(&provider) {
                return Vec::new();
            }
            s.sign_ins.insert(provider.clone(), SignInWait::default());
            s.account_notes.remove(&provider);
            fx(SettingsEffect::SignIn {
                provider,
                consent,
                fresh,
            })
        }
        A::CancelSignIn(provider) => {
            let Some(w) = s.sign_ins.get_mut(&provider).filter(|w| !w.cancelling) else {
                return Vec::new();
            };
            w.cancelling = true;
            w.job.map(Effect::CancelJob).into_iter().collect()
        }
        A::OpenSignInAgain(provider) => s
            .sign_ins
            .get(&provider)
            .filter(|w| !w.cancelling)
            .and_then(|w| w.url.clone())
            .map(Effect::OpenUrl)
            .into_iter()
            .collect(),
        A::SignOut(provider) => {
            if s.signing_out.contains(&provider) || s.sign_ins.contains_key(&provider) {
                return Vec::new();
            }
            s.signing_out.insert(provider.clone());
            s.account_notes.remove(&provider);
            fx(SettingsEffect::SignOut(provider))
        }
        A::ManageUsage => vec![Effect::OpenUrl(low_types::CHATGPT_USAGE_URL.into())],
        A::OpenLink(url) => vec![Effect::OpenUrl(url)],
        A::AddAccount => {
            s.account_draft = Some(AccountDraft::default());
            Vec::new()
        }
        A::AccountName(name) => {
            if let Some(d) = &mut s.account_draft
                && !d.saving
            {
                d.name = name;
                d.error = None;
            }
            Vec::new()
        }
        A::CancelAccount => {
            s.account_draft = None;
            Vec::new()
        }
        A::SaveAccount => {
            let Some(d) = s.account_draft.as_ref().filter(|d| !d.saving) else {
                return Vec::new();
            };
            let name = d.name.trim().to_string();
            let problem = s.account_name_problem(&name);
            let d = s.account_draft.as_mut().expect("open");
            if let Some(p) = problem {
                d.error = Some(p);
                return Vec::new();
            }
            d.name = name.clone();
            d.saving = true;
            d.error = None;
            set(
                m,
                format!("providers.{name}.type"),
                Value::String(CHATGPT.into()),
            )
        }
        A::ListModels(provider) => {
            s.servers.insert(provider.clone(), Server::Probing);
            fx(SettingsEffect::ListModels(provider))
        }
        A::AddServer => {
            s.server_draft = Some(ServerDraft {
                new: true,
                ..ServerDraft::default()
            });
            Vec::new()
        }
        A::EditServer(id) => {
            let address = s
                .str(&format!("providers.{id}.base_url"))
                .unwrap_or("")
                .to_string();
            s.server_draft = Some(ServerDraft {
                name: id,
                address,
                ..ServerDraft::default()
            });
            Vec::new()
        }
        A::ServerKey(key) => {
            if let Some(d) = &mut s.server_draft {
                d.key = key;
            }
            Vec::new()
        }
        A::SaveServer => {
            let Some(d) = &mut s.server_draft else {
                return Vec::new();
            };
            let (name, address) = (d.name.trim().to_string(), d.address.trim().to_string());
            if name.is_empty() || address.is_empty() || d.saving {
                return Vec::new();
            }
            d.saving = true;
            d.error = None;
            let key = (!d.key.is_blank()).then(|| ApiKey::new(d.key.trimmed()));
            fx(SettingsEffect::SaveServer {
                name,
                address,
                key,
                new: d.new,
            })
        }
        A::CancelServer => {
            s.server_draft = None;
            Vec::new()
        }
        A::RemoveServer(id) => {
            let key = format!("providers.{id}");
            // A write that fails puts the table back.
            if let Some(now) = s.value(&key).cloned() {
                s.confirmed.entry(key.clone()).or_insert(now);
            }
            if let Some(Value::Object(providers)) = s.config.get_mut("providers") {
                providers.remove(&id);
            }
            s.servers.remove(&id);
            if s.server_draft.as_ref().is_some_and(|d| d.name == id) {
                s.server_draft = None;
            }
            s.error = None;
            let stored = s
                .keys
                .iter()
                .any(|k| k.provider == id && matches!(k.from, KeyFrom::Keychain | KeyFrom::File));
            let mut out = fx(SettingsEffect::Unset(key));
            if stored {
                out.extend(fx(SettingsEffect::RemoveKey(id)));
            }
            out
        }
        A::AddRule(list) => {
            let rule = s.draft(&Draft::Rule(list.clone())).trim().to_string();
            if rule.is_empty() {
                return Vec::new();
            }
            fx(SettingsEffect::CheckRule { list, rule })
        }
        A::RemoveRule { list, rule } => {
            let rules: Vec<String> = s
                .scope_list(&list)
                .into_iter()
                .filter(|r| *r != rule)
                .collect();
            set(m, list, Value::from(rules))
        }
        A::AddFolder => fx(SettingsEffect::PickFolder),
        A::RemoveFolder(path) => {
            let dirs: Vec<String> = s
                .scope_list("permissions.add_dirs")
                .into_iter()
                .filter(|d| *d != path)
                .collect();
            set(m, "permissions.add_dirs".into(), Value::from(dirs))
        }
        A::AddMemoryFile => {
            let name = s.draft(&Draft::MemoryFile).trim().to_string();
            if name.is_empty() {
                return Vec::new();
            }
            s.drafts.remove(&Draft::MemoryFile);
            let mut files = s.scope_list("memory.files");
            if files.contains(&name) {
                return Vec::new();
            }
            files.push(name);
            set(m, "memory.files".into(), Value::from(files))
        }
        A::RemoveMemoryFile(name) => {
            let files: Vec<String> = s
                .scope_list("memory.files")
                .into_iter()
                .filter(|f| *f != name)
                .collect();
            set(m, "memory.files".into(), Value::from(files))
        }
        A::PortFixed(fixed) => {
            s.port_fixed = fixed && s.int("local.port").is_none();
            if !fixed && s.int("local.port").is_some() {
                // "Automatic": the port leaves config.toml.
                return set(m, "local.port".into(), Value::Null);
            }
            Vec::new()
        }
        A::LocateServer => fx(SettingsEffect::PickProgram),
        A::ShortcutSearch(q) => {
            s.keybindings.query = q;
            Vec::new()
        }
        A::Capture { action, chord } => capture(m, action, chord),
        A::ReplaceShortcut => replace(m),
        A::ResetShortcut(action) => {
            if s.keybindings.conflict.is_some_and(|c| c.action == action) {
                s.keybindings.conflict = None;
            }
            m.keymap.reset(action);
            keys_changed(m, &[action])
        }
        A::ResetAllShortcuts => {
            s.confirm = Some(Confirm::ResetShortcuts);
            Vec::new()
        }
        A::Trusted(id, on) => {
            if on {
                s.confirm = Some(Confirm::Trust(id));
                Vec::new()
            } else {
                update_project(
                    m,
                    id,
                    ProjectFlags {
                        trusted: Some(false),
                        ..ProjectFlags::default()
                    },
                )
            }
        }
        A::Pinned(id, on) => update_project(
            m,
            id,
            ProjectFlags {
                pinned: Some(on),
                ..ProjectFlags::default()
            },
        ),
        A::Rename(id) => {
            let name = m.project(&id).map(|p| p.name.clone()).unwrap_or_default();
            let s = &mut m.settings;
            s.drafts.insert(Draft::Rename, name);
            s.renaming = Some(id);
            Vec::new()
        }
        A::FinishRename => {
            let Some(id) = s.renaming.take() else {
                return Vec::new();
            };
            let name = s
                .drafts
                .remove(&Draft::Rename)
                .unwrap_or_default()
                .trim()
                .to_string();
            if m.project(&id).is_some_and(|p| p.name == name) {
                return Vec::new();
            }
            update_project(
                m,
                id,
                ProjectFlags {
                    name: Some(name),
                    ..ProjectFlags::default()
                },
            )
        }
        A::CancelRename => {
            s.renaming = None;
            s.drafts.remove(&Draft::Rename);
            Vec::new()
        }
        A::RemoveProject(id) => {
            s.confirm = Some(Confirm::RemoveProject(id));
            Vec::new()
        }
        A::AddProject => fx(SettingsEffect::AddProject),
        A::Reveal(path) => fx(SettingsEffect::Reveal(path)),
        A::Confirm => match s.confirm.take() {
            Some(Confirm::Trust(id)) => update_project(
                m,
                id,
                ProjectFlags {
                    trusted: Some(true),
                    ..ProjectFlags::default()
                },
            ),
            Some(Confirm::RemoveProject(id)) => {
                m.projects.retain(|p| p.id != id);
                fx(SettingsEffect::RemoveProject(id))
            }
            Some(Confirm::ResetShortcuts) => {
                s.keybindings.conflict = None;
                m.keymap = Keymap::new(m.keymap.platform());
                // `[keys]` goes whole: every action is on its default again.
                s.change("keys", Value::Object(Default::default()));
                fx(SettingsEffect::Unset("keys".into()))
            }
            None => Vec::new(),
        },
        A::CancelConfirm => {
            s.confirm = None;
            Vec::new()
        }
        A::MakeDefault(model) => set(m, "default_model".into(), Value::String(model)),
        A::UseModel(model) => match m.active.clone() {
            // The shell sends `Op::SetModel` to the session's engine.
            Some(session) => vec![Effect::Request(Request::Slash {
                session,
                line: format!("/model {model}"),
            })],
            None => Vec::new(),
        },
        A::PlanSearch { provider, on } => {
            let kind = format!("providers.{provider}.type");
            let mut out = Vec::new();
            if s.str(&kind).is_none() && BUILT_IN_TYPES.contains(&provider.as_str()) {
                out.extend(set(m, kind, Value::String(provider.clone())));
            }
            out.extend(set(
                m,
                format!("providers.{provider}.web_search"),
                Value::Bool(on),
            ));
            out
        }
        A::HideModel {
            provider,
            model,
            hidden,
        } => {
            let mut list = s.hidden_models(&provider);
            list.retain(|m| *m != model);
            if hidden {
                list.push(model);
            }
            // A built-in provider has no table until something is set in it; its type
            // goes first, since a table without one does not load.
            let kind = format!("providers.{provider}.type");
            let mut out = Vec::new();
            if s.str(&kind).is_none() && BUILT_IN_TYPES.contains(&provider.as_str()) {
                out.extend(set(m, kind, Value::String(provider.clone())));
            }
            out.extend(set(
                m,
                format!("providers.{provider}.hide"),
                Value::Array(list.into_iter().map(Value::String).collect()),
            ));
            out.push(Effect::LoadModelRows);
            out
        }
        A::LoadSkills => {
            if s.skills_asked {
                return Vec::new();
            }
            s.skills_asked = true;
            vec![Effect::LoadSkills(m.current_project().cloned())]
        }
        A::Skill { name, on } => {
            let mut off: Vec<String> = match s.value("skills.disabled") {
                Some(Value::Array(a)) => a
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect(),
                _ => Vec::new(),
            };
            off.retain(|n| *n != name);
            if !on {
                off.push(name);
            }
            set(
                m,
                "skills.disabled".into(),
                Value::Array(off.into_iter().map(Value::String).collect()),
            )
        }
        A::RetryPlanModels(provider) => {
            s.cloud_models.remove(&provider);
            vec![
                Effect::Settings(SettingsEffect::PlanModels(provider)),
                Effect::LoadModelRows,
            ]
        }
        A::CopyDiagnostics => {
            if s.diagnosing {
                return Vec::new();
            }
            s.diagnosing = true;
            fx(SettingsEffect::Diagnostics)
        }
        A::CheckSandbox => {
            if s.checking_sandbox {
                return Vec::new();
            }
            s.checking_sandbox = true;
            fx(SettingsEffect::CheckSandbox)
        }
        A::CheckUpdates => {
            // One request per click: none while one runs, none without an address. Before
            // Settings has read its facts (the palette opens it and checks at once), the
            // host decides: without an address it asks nobody.
            // Nor while an update is under way: its words come from this check.
            if s.checking_updates || (s.loaded && !s.facts.releases) || updating(s) {
                return Vec::new();
            }
            s.checking_updates = true;
            fx(SettingsEffect::CheckUpdates)
        }
        A::StartUpdate => {
            // From "Update" or "Try again", for a newer version LOW updates itself.
            if !matches!(s.update, UpdatePhase::Idle | UpdatePhase::Failed(_))
                || s.checking_updates
                || !can_update(s)
            {
                return Vec::new();
            }
            s.update = UpdatePhase::Starting;
            fx(SettingsEffect::StartUpdate)
        }
        A::CancelUpdate => match std::mem::take(&mut s.update) {
            // The job is cancelled when it says it started (`JobStarted` while idle).
            UpdatePhase::Starting => Vec::new(),
            UpdatePhase::Running { job, .. } => vec![Effect::CancelJob(job)],
            other => {
                s.update = other;
                Vec::new()
            }
        },
        A::RestartToUpdate => match &s.update {
            UpdatePhase::Ready { command: None, .. } => {
                s.update = UpdatePhase::Restarting;
                fx(SettingsEffect::Restart)
            }
            _ => Vec::new(),
        },
        A::CopyUpdateCommand => update_command(s).map(Effect::Copy).into_iter().collect(),
        A::Updated(result) => {
            let (level, text) = updated_words(&result);
            m.toast(level, text);
            Vec::new()
        }
        A::RunSetupAgain => {
            drop_drafts(s);
            // Onboarding's own reopen ("Set up a model"), then back to its first step.
            let mut out = super::reduce(m, AppAction::Ui(UiAction::SetUpModel));
            let welcome = OnboardingAction::GoTo(Step::Welcome);
            out.extend(super::reduce(
                m,
                AppAction::Ui(UiAction::Onboarding(welcome)),
            ));
            out
        }
    }
}

/// Settings opened at `target` (the route is already Settings): read everything again.
/// `UiAction::OpenSettings` comes here too.
pub(crate) fn open(m: &mut AppModel, target: Option<Target>) -> Vec<Effect> {
    let s = &mut m.settings;
    drop_drafts(s);
    s.query.clear();
    s.revealed = None;
    s.probed = false;
    if let Some(t) = target {
        s.section = t.section;
        s.revealed = t.row;
    }
    let mut out = fx(SettingsEffect::Load);
    if s.section == Section::Providers {
        out.extend(probe(s));
    }
    out
}

/// Settings closed (`UiAction::LeaveRoute`): a key typed and not saved is dropped.
pub(crate) fn left(m: &mut AppModel) {
    drop_drafts(&mut m.settings);
}

/// Ask Ollama and the custom servers for their models, once per opening.
fn probe(s: &mut Settings) -> Vec<Effect> {
    if s.probed || !s.loaded {
        return Vec::new();
    }
    s.probed = true;
    let mut out = Vec::new();
    for id in std::iter::once("ollama".to_string()).chain(s.custom_servers()) {
        s.servers.insert(id.clone(), Server::Probing);
        out.push(Effect::Settings(SettingsEffect::ListModels(id)));
    }
    out.extend(plan_models(s));
    out
}

/// The heading a plan's models are listed under, as `models.list` names it: "ChatGPT plan ·
/// ada@example.com".
fn plan_heading(a: &AccountRow) -> String {
    match a.account.label.as_deref().or(a.account.email.as_deref()) {
        Some(l) => format!("ChatGPT plan · {l}"),
        None => "ChatGPT plan".into(),
    }
}

/// List the models of the signed-in plans whose models are not known yet.
fn plan_models(s: &Settings) -> Vec<Effect> {
    s.accounts
        .iter()
        .filter(|a| chatgpt::plan_ready(&a.account) && !s.cloud_models.contains_key(&a.provider))
        .map(|a| Effect::Settings(SettingsEffect::PlanModels(a.provider.clone())))
        .collect()
}

/// Put an account the host reported into its row (a new row for a new slot).
fn put_account(s: &mut Settings, provider: &str, account: AccountInfo) {
    match s.accounts.iter_mut().find(|a| a.provider == provider) {
        Some(row) => row.account = account,
        None => s.accounts.push(AccountRow {
            search_refused: Vec::new(),
            provider: provider.to_string(),
            account,
            stored: None,
        }),
    }
}

fn set(m: &mut AppModel, key: String, value: Value) -> Vec<Effect> {
    let s = &mut m.settings;
    if s.scope != Scope::User {
        return set_in(s, key, value);
    }
    if key == "local.port" && !value.is_null() {
        s.port_fixed = false;
    }
    s.change(&key, value.clone());
    if value.is_null() {
        // "Default", "Automatic": the key leaves config.toml, comments kept.
        return fx(SettingsEffect::Unset(key));
    }
    fx(SettingsEffect::Set { key, value })
}

/// A change in a project's file of this computer: shown at once in its layer, which the
/// answer replaces. A key a project cannot hold is refused here.
fn set_in(s: &mut Settings, key: String, value: Value) -> Vec<Effect> {
    let scope = s.scope;
    if !scope.writable() || !project_may_set(&key) {
        s.error = Some(PROJECT_HOLDS.to_string());
        return Vec::new();
    }
    s.error = None;
    *s.pending.entry(key.clone()).or_default() += 1;
    let layer = s.layers.layer_mut(scope);
    if value.is_null() {
        remove(&mut layer.values, &key);
        return fx(SettingsEffect::UnsetIn { scope, key });
    }
    put(&mut layer.values, &key, value.clone());
    fx(SettingsEffect::SetIn { scope, key, value })
}

/// Take a dotted key out of a JSON object.
fn remove(config: &mut Value, key: &str) {
    let (table, last) = match key.rsplit_once('.') {
        Some((t, k)) => (Some(t), k),
        None => (None, key),
    };
    let mut at = config;
    for part in table.into_iter().flat_map(|t| t.split('.')) {
        match at.get_mut(part) {
            Some(next) => at = next,
            None => return,
        }
    }
    if let Value::Object(map) = at {
        map.remove(last);
    }
}

/// Change a project: shown at once; the host's re-list puts it right if it fails.
fn update_project(m: &mut AppModel, id: ProjectId, flags: ProjectFlags) -> Vec<Effect> {
    if let Some(p) = m.projects.iter_mut().find(|p| p.id == id) {
        if let Some(n) = flags.name.as_ref().filter(|n| !n.is_empty()) {
            p.name = n.clone();
        }
        if let Some(on) = flags.pinned {
            p.pinned = on;
        }
        if let Some(on) = flags.trusted {
            p.trusted = on;
        }
    }
    m.settings.error = None;
    fx(SettingsEffect::UpdateProject { id, flags })
}

/// `default_model` was written: the model manager shows it, and a toast says what it
/// does, with "Use in this session" when the session on screen uses another model
/// (ui-spec.md 11.4 D12: "Make default" changes new sessions only).
fn default_set(m: &mut AppModel, model: &str) {
    m.models.default_model = Some(model.to_string());
    let name = model.split_once('/').map_or(model, |(_, n)| n);
    let other = m.active_row().is_some_and(|r| r.live && r.model != model);
    let action = other.then(|| ToastAction {
        label: USE_IN_THIS_SESSION.into(),
        then: UiAction::Settings(SettingsAction::UseModel(model.to_string())),
    });
    m.toast_with(
        Level::Info,
        format!("{name} is the default for new sessions."),
        action,
    );
}

/// Apply what came of a Settings effect.
pub(crate) fn done(m: &mut AppModel, o: SettingsOutcome) -> Vec<Effect> {
    use SettingsOutcome as O;
    let s = &mut m.settings;
    match o {
        O::Loaded(l) => {
            let Loaded {
                config,
                error,
                keys,
                accounts,
                themes,
                theme,
                show_thinking,
                facts,
                layers,
            } = *l;
            s.layers = layers;
            if s.layers.folder.is_none() {
                s.scope = Scope::User;
            }
            s.config = config;
            s.parse_error = error;
            s.keys = keys;
            s.accounts = accounts;
            s.themes = themes;
            s.theme = theme;
            s.show_thinking = show_thinking;
            s.facts = facts;
            s.confirmed.clear();
            s.pending.clear();
            s.port_fixed = false;
            s.loaded = true;
            // `[keys]` as the file has it now, which another frontend may have changed.
            if let Some(keys) = s.config.get("keys") {
                m.keymap = Keymap::from_json(m.keymap.platform(), keys);
            }
            let s = &mut m.settings;
            if s.section == Section::Providers {
                return probe(s);
            }
            Vec::new()
        }
        O::Saved { key, value, result } => {
            // The new account's slot: on to its sign-in, or say why it was not saved.
            let account = s
                .account_draft
                .as_ref()
                .filter(|d| d.saving && key == format!("providers.{}.type", d.name))
                .map(|d| d.name.clone());
            let mut fx = Vec::new();
            if let Some(name) = account {
                match &result {
                    Ok(()) => {
                        s.account_draft = None;
                        put_account(s, &name, AccountInfo::default());
                        s.sign_ins.insert(name.clone(), SignInWait::default());
                        fx = vec![
                            Effect::Settings(SettingsEffect::LoadAccounts),
                            Effect::Settings(SettingsEffect::SignIn {
                                provider: name,
                                consent: false,
                                fresh: false,
                            }),
                        ];
                    }
                    Err(e) => {
                        if let Some(d) = &mut s.account_draft {
                            d.saving = false;
                            d.error = Some(e.clone());
                        }
                    }
                }
            }
            let left = s.pending.get(&key).copied().unwrap_or(1).saturating_sub(1);
            if left == 0 {
                s.pending.remove(&key);
            } else {
                s.pending.insert(key.clone(), left);
            }
            match result {
                Ok(()) => {
                    let default = (key == "default_model")
                        .then(|| value.as_str().map(str::to_string))
                        .flatten();
                    if default.is_some() {
                        m.has_model = true;
                    }
                    m.settings.confirmed.insert(key, value);
                    if let Some(model) = default {
                        default_set(m, &model);
                    }
                }
                Err(e) => {
                    let before = s.confirmed.get(&key).cloned().unwrap_or(Value::Null);
                    // `[keys]` was not written: the keymap goes back to what the file has.
                    if key == "keys" {
                        m.keymap = Keymap::from_json(m.keymap.platform(), &before);
                    }
                    let s = &mut m.settings;
                    put(&mut s.config, &key, before);
                    // A new account's failure is said in its own row.
                    if !m
                        .settings
                        .account_draft
                        .as_ref()
                        .is_some_and(|d| d.error.is_some())
                    {
                        m.settings.error = Some(e);
                    }
                }
            }
            fx
        }
        O::SavedIn { key, result, .. } => {
            let left = s.pending.get(&key).copied().unwrap_or(1).saturating_sub(1);
            if left == 0 {
                s.pending.remove(&key);
            } else {
                s.pending.insert(key.clone(), left);
            }
            match result {
                Ok(layers) => s.layers.project = layers.project,
                Err(e) => {
                    s.error = Some(e);
                    // What the file holds now: the answer to a read of the layers.
                    let folder = s.layers.folder.clone().map(PathBuf::from);
                    return vec![Effect::Terminal(super::action::TerminalEffect::Layers(
                        folder,
                    ))];
                }
            }
            Vec::new()
        }
        O::Prefs(result) => {
            let before = s.prefs_before.take();
            if let Err(e) = result {
                if let Some((theme, show)) = before {
                    s.theme = theme;
                    s.show_thinking = show;
                }
                s.error = Some(e);
            }
            Vec::new()
        }
        O::KeySaved { provider, result } => match result {
            Ok(()) => {
                if let Some(e) = &mut s.key_edit {
                    e.draft = ApiKey::default();
                    e.saving = false;
                }
                s.key_tests.insert(provider.clone(), KeyTest::Testing);
                vec![
                    Effect::Settings(SettingsEffect::LoadKeys),
                    Effect::Settings(SettingsEffect::TestKey(provider)),
                ]
            }
            Err(error) => {
                if let Some(e) = &mut s.key_edit {
                    e.saving = false;
                    e.error = Some(error);
                }
                Vec::new()
            }
        },
        O::KeyRemoved { provider, result } => {
            match result {
                Ok(()) => {
                    s.key_tests.remove(&provider);
                }
                Err(e) => s.error = Some(e),
            }
            fx(SettingsEffect::LoadKeys)
        }
        O::Keys(keys) => {
            s.keys = keys;
            Vec::new()
        }
        O::Accounts(accounts) => {
            s.accounts = accounts;
            // A plan signed out of offers its models no more.
            let ready: BTreeSet<&str> = s
                .accounts
                .iter()
                .filter(|a| chatgpt::plan_ready(&a.account))
                .map(|a| a.provider.as_str())
                .collect();
            let gone: Vec<String> = s
                .cloud_models
                .keys()
                .filter(|p| s.accounts.iter().any(|a| a.provider == **p))
                .filter(|p| !ready.contains(p.as_str()))
                .cloned()
                .collect();
            for p in gone {
                s.cloud_models.remove(&p);
            }
            if s.loaded { plan_models(s) } else { Vec::new() }
        }
        O::JobStarted { id, job } => {
            let mut out = Vec::new();
            if let SettingsJob::SignIn(p) = &job
                && let Some(w) = s.sign_ins.get_mut(p)
                && w.job.is_none()
            {
                w.job = Some(id);
                if w.cancelling {
                    out.push(Effect::CancelJob(id));
                }
            }
            if job == SettingsJob::Update {
                match s.update {
                    UpdatePhase::Starting => {
                        s.update = UpdatePhase::Running {
                            job: id,
                            done: 0,
                            total: 0,
                            note: String::new(),
                        };
                    }
                    // Cancelled before it started: its end is not shown.
                    _ => out.push(Effect::CancelJob(id)),
                }
            }
            s.jobs.insert(id, job);
            if let Some(event) = m.early.remove(&id) {
                out.extend(job_event(m, id, event).unwrap_or_default());
            }
            out
        }
        O::JobFailed { job, error } => {
            match job {
                SettingsJob::KeyTest(p) => {
                    s.key_tests.insert(p, KeyTest::Failed(error));
                }
                SettingsJob::ServerList(p) => {
                    s.servers.insert(p, Server::Unreachable(error));
                }
                SettingsJob::SignIn(p) => {
                    s.sign_ins.remove(&p);
                    s.account_notes.insert(
                        p,
                        AccountNote {
                            error: true,
                            text: error,
                        },
                    );
                }
                SettingsJob::SignOut(p) => {
                    s.signing_out.remove(&p);
                    s.account_notes.insert(
                        p,
                        AccountNote {
                            error: true,
                            text: error,
                        },
                    );
                }
                SettingsJob::PlanModels(_) => {}
                SettingsJob::Update => {
                    // It did not start, or "Restart now" could not get LOW to restart
                    // into it.
                    if matches!(s.update, UpdatePhase::Starting | UpdatePhase::Restarting) {
                        s.update = UpdatePhase::Failed(error);
                    }
                }
            }
            Vec::new()
        }
        O::ServerSaved { name, result } => match result {
            Ok(config) => {
                s.server_draft = None;
                if let Some(p) = lookup(&config, "providers") {
                    put(&mut s.config, "providers", p.clone());
                }
                s.servers.insert(name.clone(), Server::Probing);
                vec![
                    Effect::Settings(SettingsEffect::LoadKeys),
                    Effect::Settings(SettingsEffect::ListModels(name)),
                ]
            }
            Err(e) => {
                if let Some(d) = &mut s.server_draft {
                    d.saving = false;
                    d.key = ApiKey::default();
                    d.error = Some(e);
                }
                Vec::new()
            }
        },
        O::RuleChecked { list, rule, result } => match result {
            Err(e) => {
                s.row_errors.insert(list, e);
                Vec::new()
            }
            Ok(()) => {
                s.row_errors.remove(&list);
                s.drafts.remove(&Draft::Rule(list.clone()));
                let mut rules = s.scope_list(&list);
                if rules.contains(&rule) {
                    return Vec::new();
                }
                rules.push(rule);
                set(m, list, Value::from(rules))
            }
        },
        O::FolderPicked(path) => {
            let Some(path) = path else {
                return Vec::new();
            };
            let path = path.display().to_string();
            let mut dirs = s.scope_list("permissions.add_dirs");
            if dirs.contains(&path) {
                return Vec::new();
            }
            dirs.push(path);
            set(m, "permissions.add_dirs".into(), Value::from(dirs))
        }
        O::Diagnostics(text) => {
            s.diagnosing = false;
            m.toast(Level::Info, COPIED_DIAGNOSTICS);
            vec![Effect::Copy(text)]
        }
        O::Sandbox(status) => {
            s.checking_sandbox = false;
            s.facts.sandbox = Some(status);
            Vec::new()
        }
        O::Updates(result) => {
            s.checking_updates = false;
            s.updates = Some(result);
            Vec::new()
        }
        O::ProgramPicked(path) => match path {
            Some(p) => set(
                m,
                "local.server_binary".into(),
                Value::String(p.display().to_string()),
            ),
            None => Vec::new(),
        },
        O::ProjectFailed(e) => {
            s.error = Some(e);
            vec![Effect::LoadProjects]
        }
    }
}

/// A job event for a job Settings started; the event back when it is not one of them.
pub(crate) fn job_event(
    m: &mut AppModel,
    id: JobId,
    event: JobEvent,
) -> Result<Vec<Effect>, JobEvent> {
    let s = &mut m.settings;
    let Some(job) = s.jobs.get(&id).cloned() else {
        return Err(event);
    };
    if job == SettingsJob::Update {
        return Ok(update_event(m, id, event));
    }
    let JobEvent::Finished { ok, message, data } = event else {
        // A sign-in's page opens once, in the system browser.
        if let (SettingsJob::SignIn(p), JobEvent::OpenUrl { url }) = (&job, &event)
            && let Some(w) = s.sign_ins.get_mut(p).filter(|w| w.job == Some(id))
        {
            return Ok(w.open(url).map(Effect::OpenUrl).into_iter().collect());
        }
        return Ok(Vec::new());
    };
    s.jobs.remove(&id);
    match job {
        SettingsJob::SignIn(provider) => {
            let wait = s.sign_ins.remove(&provider).unwrap_or_default();
            let result = data
                .filter(|_| ok)
                .and_then(|d| serde_json::from_value::<SignInResult>(d).ok());
            let Some(r) = result else {
                if !wait.cancelling && !chatgpt::is_cancelled(&message) {
                    s.account_notes.insert(
                        provider,
                        AccountNote {
                            error: true,
                            text: message,
                        },
                    );
                }
                return Ok(Vec::new());
            };
            let welcome = r.first_time && chatgpt::plan_ready(&r.account);
            put_account(s, &provider, r.account);
            s.cloud_models.remove(&provider);
            if welcome {
                m.plan_welcome = true;
            }
            return Ok(fx(SettingsEffect::LoadAccounts));
        }
        SettingsJob::SignOut(provider) => {
            s.signing_out.remove(&provider);
            let result = data
                .filter(|_| ok)
                .and_then(|d| serde_json::from_value::<SignOutResult>(d).ok());
            match result {
                Some(r) => {
                    if !r.revoked {
                        s.account_notes.insert(
                            provider.clone(),
                            AccountNote {
                                error: false,
                                text: chatgpt::NOT_CONFIRMED.into(),
                            },
                        );
                    }
                    put_account(s, &provider, r.account);
                    s.cloud_models.remove(&provider);
                }
                None => {
                    s.account_notes.insert(
                        provider,
                        AccountNote {
                            error: true,
                            text: message,
                        },
                    );
                }
            }
            return Ok(fx(SettingsEffect::LoadAccounts));
        }
        SettingsJob::PlanModels(provider) => {
            if let Some(l) = data
                .filter(|_| ok)
                .and_then(|d| serde_json::from_value::<ModelList>(d).ok())
            {
                s.cloud_models
                    .insert(provider, l.models.into_iter().map(|m| m.id).collect());
            }
        }
        SettingsJob::KeyTest(provider) => {
            let result = data.and_then(|d| serde_json::from_value::<KeyCheckResult>(d).ok());
            let test = match result {
                Some(r) => {
                    if !r.models.is_empty() {
                        s.cloud_models.insert(provider.clone(), r.models);
                    }
                    if r.check == KeyCheck::Works
                        && s.key_edit.as_ref().is_some_and(|e| e.provider == provider)
                    {
                        s.key_edit = None;
                    }
                    KeyTest::Done {
                        check: r.check,
                        message,
                    }
                }
                None => KeyTest::Failed(message),
            };
            s.key_tests.insert(provider, test);
        }
        SettingsJob::ServerList(provider) => {
            let list = data.and_then(|d| serde_json::from_value::<ModelList>(d).ok());
            let server = match list {
                Some(l) if ok => Server::Reachable {
                    models: l.models.into_iter().map(|m| m.id).collect(),
                    address: l.base_url,
                },
                _ => Server::Unreachable(message),
            };
            s.servers.insert(provider, server);
        }
        // [`update_event`] has it.
        SettingsJob::Update => {}
    }
    Ok(Vec::new())
}

/// An event of the update job: its progress, then ready or failed. A ready update that
/// LOW puts in place restarts LOW at once when nothing is working ([`anything_working`]);
/// a frontend may still decline (a message box holds text not sent), and then "Restart
/// now" stays. Events of a job that was cancelled change nothing.
fn update_event(m: &mut AppModel, id: JobId, event: JobEvent) -> Vec<Effect> {
    let s = &mut m.settings;
    let ours = matches!(&s.update, UpdatePhase::Running { job, .. } if *job == id);
    match event {
        JobEvent::Progress {
            done: d,
            total: t,
            note: n,
            ..
        } => {
            if let UpdatePhase::Running {
                job,
                done,
                total,
                note,
            } = &mut s.update
                && *job == id
            {
                (*done, *total, *note) = (d, t, n);
            }
            Vec::new()
        }
        JobEvent::Finished { ok, message, data } => {
            s.jobs.remove(&id);
            if !ours {
                return Vec::new();
            }
            let done = data
                .filter(|_| ok)
                .and_then(|d| serde_json::from_value::<low_types::UpdateDone>(d).ok());
            s.update = match done {
                Some(d) => UpdatePhase::Ready {
                    version: d.version,
                    command: d.command,
                },
                None if ok => UpdatePhase::Idle,
                None => UpdatePhase::Failed(message),
            };
            let restart = matches!(s.update, UpdatePhase::Ready { command: None, .. })
                && !anything_working(m);
            if restart {
                fx(SettingsEffect::Restart)
            } else {
                Vec::new()
            }
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_provider_s_last_key_test_reads_as_its_state_line_says() {
        let day = 86_400_000;
        let c = super::KeyChecked {
            at_ms: 10 * day,
            ok: true,
            latency_ms: Some(420),
        };
        assert_eq!(
            super::checked_words(&c, 10 * day + 5),
            "tested today, 420 ms"
        );
        let c = super::KeyChecked { ok: false, ..c };
        assert_eq!(
            super::checked_words(&c, 11 * day),
            "the last test failed yesterday"
        );
        let c = super::KeyChecked {
            ok: true,
            latency_ms: None,
            ..c
        };
        assert_eq!(super::checked_words(&c, 13 * day), "tested 3 days ago");
    }

    use super::*;
    use crate::app::{AppAction, Outcome, UiAction};
    use serde_json::json;

    fn act(m: &mut AppModel, a: SettingsAction) -> Vec<Effect> {
        m.apply(AppAction::Ui(UiAction::Settings(a)))
    }

    fn out(m: &mut AppModel, o: SettingsOutcome) -> Vec<Effect> {
        m.apply(AppAction::Done(Outcome::Settings(o)))
    }

    fn loaded() -> AppModel {
        let mut m = AppModel::new(true);
        act(&mut m, SettingsAction::Open(None));
        out(
            &mut m,
            SettingsOutcome::Loaded(Box::new(Loaded {
                config: json!({
                    "app": {"density": "comfortable", "notify": {"sound": false}},
                    "context": {"warn_pct": 70},
                    "permissions": {"allow": ["read"]},
                    "providers": {"lab": {"type": "openai-compatible", "base_url": "http://x:1/v1"}},
                }),
                theme: "low-dark".into(),
                ..Loaded::default()
            })),
        );
        m
    }

    #[test]
    fn the_apps_rows_are_marked_and_each_row_says_when_it_applies() {
        let apps: Vec<&str> = ROWS
            .iter()
            .filter(|r| r.shows == Shows::Apps)
            .map(|r| r.id)
            .collect();
        assert_eq!(apps.len(), 21, "{apps:?}");
        assert!(ROWS.iter().all(|r| r.shows != Shows::Terminal));
        for r in ROWS {
            if r.shows == Shows::Apps {
                let restart = r.id == "advanced.renderer";
                assert_eq!(r.applies == Applies::Restart, restart, "{}", r.id);
                assert!(restart || r.applies == Applies::App, "{}", r.id);
            }
        }
        let class = |id: &str| row_by_id(id).unwrap().applies;
        assert_eq!(class("context.warn_pct"), Applies::Now);
        assert_eq!(class("cache.tail_ttl"), Applies::NextContext);
        assert_eq!(class("default_model"), Applies::NewSessions);
        assert_eq!(class("local.port"), Applies::NextLoad);
        assert_eq!(Applies::Now.saved(), None);
        assert!(
            Applies::NextLoad
                .saved()
                .unwrap()
                .contains("next time a model loads")
        );
    }

    /// Allow everything is not offered as a project's default mode: the engine refuses a
    /// project's file that sets it.
    #[test]
    fn allow_everything_is_the_default_only_in_your_settings() {
        let mut m = loaded();
        let row = row_by_id("permissions.default_mode").unwrap();
        let all = MODES.last().unwrap();
        assert_eq!(all.value, V::Str("allow-all"));
        assert_eq!(m.settings.choice_reason(row, all), None);
        m.settings.layers.folder = Some("/work/api".into());
        act(&mut m, SettingsAction::Scope(Scope::ProjectLocal));
        assert_eq!(m.settings.scope, Scope::ProjectLocal);
        assert_eq!(
            m.settings.choice_reason(row, all).as_deref(),
            Some(words::ALLOW_ALL_DEFAULT_USER_ONLY)
        );
        assert_eq!(m.settings.choice_reason(row, &MODES[2]), None);
    }

    #[test]
    fn a_rule_added_for_this_project_and_you_lists_only_that_file_s_rules() {
        let mut m = loaded();
        m.settings.layers.folder = Some("/work/api".into());
        m.settings.layers.project = vec![Layer {
            scope: Scope::ProjectLocal,
            file: "/work/api/.low/settings.local.toml".into(),
            values: json!({"permissions": {"allow": ["grep"]}}),
            trusted: true,
            error: None,
        }];
        act(&mut m, SettingsAction::Scope(Scope::ProjectLocal));
        assert_eq!(m.settings.scope_list("permissions.allow"), ["grep"]);
        let fx = out(
            &mut m,
            SettingsOutcome::RuleChecked {
                list: "permissions.allow".into(),
                rule: "bash(cargo test*)".into(),
                result: Ok(()),
            },
        );
        // Your own "read" is not copied into the project's file.
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::SetIn {
                scope: Scope::ProjectLocal,
                key: "permissions.allow".into(),
                value: json!(["grep", "bash(cargo test*)"]),
            })]
        );
        let fx = act(
            &mut m,
            SettingsAction::RemoveRule {
                list: "permissions.allow".into(),
                rule: "grep".into(),
            },
        );
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::SetIn {
                scope: Scope::ProjectLocal,
                key: "permissions.allow".into(),
                value: json!(["bash(cargo test*)"]),
            })]
        );
        // Your scope still reads config.toml.
        act(&mut m, SettingsAction::Scope(Scope::User));
        assert_eq!(m.settings.scope_list("permissions.allow"), ["read"]);
    }

    #[test]
    fn a_project_holds_only_a_session_s_settings() {
        for key in [
            "default_model",
            "default_effort",
            "permissions.allow",
            "context.warn_pct",
            "memory.files",
            "anthropic.fallbacks",
            "mcp.servers.files.enabled",
            "hooks.pre_tool_use",
        ] {
            assert!(project_may_set(key), "{key}");
        }
        for key in [
            "ui.theme",
            "app.density",
            "local.port",
            "mcp.max_tools_full",
            "sandbox.enabled",
            "default_model.x",
            "permissions",
        ] {
            assert!(!project_may_set(key), "{key}");
        }
        assert!(providers_intro(true).contains("credentials.toml"));
        assert!(key_help(false).contains("keychain"));
    }

    #[test]
    fn a_change_in_this_project_for_you_goes_to_its_file_and_never_to_the_shared_one() {
        let mut m = loaded();
        // Outside a project only your settings can be chosen.
        act(&mut m, SettingsAction::Scope(Scope::ProjectLocal));
        assert_eq!(m.settings.scope, Scope::User);
        m.settings.layers.folder = Some("/work/api".into());
        act(&mut m, SettingsAction::Scope(Scope::Project));
        assert_eq!(
            m.settings.scope,
            Scope::User,
            "the shared file is never written"
        );
        act(&mut m, SettingsAction::Scope(Scope::ProjectLocal));
        assert_eq!(m.settings.scope, Scope::ProjectLocal);
        let fx = act(
            &mut m,
            SettingsAction::Set {
                key: "context.warn_pct".into(),
                value: json!(60),
            },
        );
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::SetIn {
                scope: Scope::ProjectLocal,
                key: "context.warn_pct".into(),
                value: json!(60),
            })]
        );
        // Shown at once in its layer; your own value is untouched.
        let layer = m.settings.layers.layer(Scope::ProjectLocal).unwrap();
        assert_eq!(lookup(&layer.values, "context.warn_pct"), Some(&json!(60)));
        assert_eq!(m.settings.int("context.warn_pct"), Some(70));
        // A key a project cannot hold is refused before any write.
        let fx = act(
            &mut m,
            SettingsAction::Set {
                key: "app.density".into(),
                value: json!("compact"),
            },
        );
        assert!(fx.is_empty());
        assert_eq!(m.settings.error.as_deref(), Some(PROJECT_HOLDS));
        // A failed write reads the layers again.
        let fx = out(
            &mut m,
            SettingsOutcome::SavedIn {
                scope: Scope::ProjectLocal,
                key: "context.warn_pct".into(),
                result: Err("cannot write".into()),
            },
        );
        assert_eq!(
            fx,
            [Effect::Terminal(
                super::super::action::TerminalEffect::Layers(Some(PathBuf::from("/work/api")))
            )]
        );
        assert_eq!(m.settings.error.as_deref(), Some("cannot write"));
        // "Default" takes the key out of the file.
        let fx = act(
            &mut m,
            SettingsAction::Set {
                key: "context.warn_pct".into(),
                value: Value::Null,
            },
        );
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::UnsetIn {
                scope: Scope::ProjectLocal,
                key: "context.warn_pct".into(),
            })]
        );
    }

    #[test]
    fn a_removed_server_comes_back_when_the_write_fails() {
        let mut m = loaded();
        assert_eq!(m.settings.custom_servers(), ["lab"]);
        let fx = act(&mut m, SettingsAction::RemoveServer("lab".into()));
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::Unset(
                "providers.lab".into()
            ))],
            "no key is stored for it"
        );
        assert!(m.settings.custom_servers().is_empty(), "gone at once");
        out(
            &mut m,
            SettingsOutcome::Saved {
                key: "providers.lab".into(),
                value: Value::Null,
                result: Err("config.toml is read-only".into()),
            },
        );
        assert_eq!(m.settings.custom_servers(), ["lab"]);
        assert_eq!(
            m.settings.error.as_deref(),
            Some("config.toml is read-only")
        );
    }

    #[test]
    fn every_row_is_in_the_table_once_with_its_key() {
        let mut ids = BTreeSet::new();
        for r in ROWS {
            assert!(ids.insert(r.id), "{} twice", r.id);
            // The renderer row kept its id when it became stored: the settings-rows
            // fixture and the Mac name it so.
            if let Some(k) = r.key().filter(|_| r.id != "advanced.renderer") {
                assert_eq!(r.id, k, "a stored row is named by its key");
            }
        }
        for s in Section::ALL {
            if !matches!(s, Section::Keybindings | Section::Projects | Section::Mcp) {
                assert!(rows_in(s).next().is_some(), "{s:?} has rows");
            }
        }
        assert_eq!(row_by_id("app.text_scale").unwrap().choices().len(), 6);
    }

    #[test]
    fn opening_loads_and_shows_the_target_row() {
        let mut m = AppModel::new(true);
        let fx = act(
            &mut m,
            SettingsAction::Open(Some(Target {
                section: Section::Context,
                row: Some("context.warn_pct".into()),
            })),
        );
        assert_eq!(fx, [Effect::Settings(SettingsEffect::Load)]);
        assert_eq!(m.settings.section, Section::Context);
        let search = m.settings.search(&[]);
        assert!(m.settings.highlighted(&search, "context.warn_pct"));
        act(&mut m, SettingsAction::Section(Section::General));
        assert!(!m.settings.highlighted(&search, "context.warn_pct"));
    }

    #[test]
    fn the_renderer_row_writes_app_renderer() {
        let mut m = loaded();
        let row = row_by_id("advanced.renderer").unwrap();
        assert_eq!(row.store, Store::Config("app.renderer"));
        assert_eq!(unavailable_reason(row), None, "it can be changed");
        // Nothing in config.toml yet: no choice is shown until the host says.
        assert_eq!(m.settings.choice_index(row), None);
        let fx = act(
            &mut m,
            SettingsAction::Set {
                key: "app.renderer".into(),
                value: json!("opengl"),
            },
        );
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::Set {
                key: "app.renderer".into(),
                value: json!("opengl")
            })]
        );
        assert_eq!(m.settings.choice_index(row), Some(1), "OpenGL");
        let labels: Vec<&str> = row.choices().iter().map(|c| c.label).collect();
        assert_eq!(labels, ["Automatic", "OpenGL", "wgpu"]);
    }

    /// `LOW_RENDERER` wins; then `[app] renderer`; Automatic is wgpu on macOS and OpenGL
    /// elsewhere, and a build without wgpu takes `wgpu` as Automatic.
    #[test]
    fn the_renderer_follows_the_env_then_the_key_then_the_platform() {
        use Backend::{Glow, Wgpu};
        use RenderPlatform::{MacOs, Other, Windows};
        let table: [(Option<&str>, &str, RenderPlatform, Backend); 21] = [
            (None, "auto", MacOs, Wgpu),
            (None, "auto", Windows, Glow),
            (None, "auto", Other, Glow),
            (None, "opengl", MacOs, Glow),
            (None, "opengl", Windows, Glow),
            (None, "opengl", Other, Glow),
            (None, "wgpu", MacOs, Wgpu),
            (None, "wgpu", Windows, Wgpu),
            (None, "wgpu", Other, Glow),
            (None, "", MacOs, Wgpu),
            (None, "vulkan", Windows, Glow),
            // The environment wins over the key.
            (Some("glow"), "wgpu", MacOs, Glow),
            (Some("glow"), "auto", MacOs, Glow),
            (Some("wgpu"), "opengl", MacOs, Wgpu),
            (Some("wgpu"), "opengl", Windows, Wgpu),
            (Some("wgpu"), "auto", Other, Glow),
            (Some("glow"), "auto", Other, Glow),
            // An empty or unknown value leaves the key to decide.
            (Some(""), "opengl", MacOs, Glow),
            (Some("metal"), "wgpu", Windows, Wgpu),
            (Some(""), "auto", MacOs, Wgpu),
            (Some(" glow "), "auto", Windows, Glow),
        ];
        for (env, key, platform, want) in table {
            assert_eq!(
                choose_renderer(env, key, platform),
                want,
                "{env:?} {key:?} {platform:?}"
            );
        }
        assert_eq!(Glow.name(), "glow");
        assert_eq!(Wgpu.name(), "wgpu");
    }

    #[test]
    fn a_change_shows_at_once_and_goes_back_when_the_write_fails() {
        let mut m = loaded();
        let fx = act(
            &mut m,
            SettingsAction::Set {
                key: "app.density".into(),
                value: json!("compact"),
            },
        );
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::Set {
                key: "app.density".into(),
                value: json!("compact")
            })]
        );
        assert_eq!(m.settings.str("app.density"), Some("compact"));
        assert_eq!(m.settings.pending(), 1);
        out(
            &mut m,
            SettingsOutcome::Saved {
                key: "app.density".into(),
                value: json!("compact"),
                result: Err("cannot write config.toml".into()),
            },
        );
        assert_eq!(m.settings.str("app.density"), Some("comfortable"));
        assert_eq!(
            m.settings.error.as_deref(),
            Some("cannot write config.toml")
        );
        assert_eq!(m.settings.pending(), 0);
        // A new key is created where there was none.
        act(
            &mut m,
            SettingsAction::Set {
                key: "app.notify.finished".into(),
                value: json!(false),
            },
        );
        assert_eq!(m.settings.value("app.notify.finished"), Some(&json!(false)));
        assert!(m.settings.error.is_none());
    }

    #[test]
    fn a_rule_is_added_only_once_it_parses() {
        let mut m = loaded();
        let list = "permissions.allow".to_string();
        act(
            &mut m,
            SettingsAction::Draft(Draft::Rule(list.clone()), "bash(cargo test".into()),
        );
        let fx = act(&mut m, SettingsAction::AddRule(list.clone()));
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::CheckRule {
                list: list.clone(),
                rule: "bash(cargo test".into()
            })]
        );
        out(
            &mut m,
            SettingsOutcome::RuleChecked {
                list: list.clone(),
                rule: "bash(cargo test".into(),
                result: Err("missing `)`".into()),
            },
        );
        assert_eq!(
            m.settings.row_errors.get(&list).map(String::as_str),
            Some("missing `)`")
        );
        assert_eq!(
            m.settings.draft(&Draft::Rule(list.clone())),
            "bash(cargo test"
        );
        let fx = out(
            &mut m,
            SettingsOutcome::RuleChecked {
                list: list.clone(),
                rule: "bash(cargo test*)".into(),
                result: Ok(()),
            },
        );
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::Set {
                key: list.clone(),
                value: json!(["read", "bash(cargo test*)"])
            })]
        );
        assert!(m.settings.row_errors.is_empty());
        let fx = act(
            &mut m,
            SettingsAction::RemoveRule {
                list: list.clone(),
                rule: "read".into(),
            },
        );
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::Set {
                key: list,
                value: json!(["bash(cargo test*)"])
            })]
        );
    }

    #[test]
    fn search_dims_sections_and_highlights_rows() {
        let mut m = loaded();
        act(&mut m, SettingsAction::Search("text size".into()));
        let r = m.settings.search(&[]);
        assert!(r.active);
        assert!(r.highlighted("app.text_scale"));
        assert!(!r.highlighted("app.density"));
        assert!(!r.dimmed(Section::Appearance));
        assert!(r.dimmed(Section::General));
        act(&mut m, SettingsAction::Search("mem".into()));
        let r = m.settings.search(&[]);
        assert!(r.highlighted("app.low_memory") && r.highlighted("memory.files"));
        assert!(!r.dimmed(Section::Context));
        act(&mut m, SettingsAction::Search("sidebar".into()));
        let r = m.settings.search(&[]);
        assert!(r.highlighted("shortcut.view.sidebar"));
        assert!(!r.dimmed(Section::Keybindings));
        act(&mut m, SettingsAction::Search("  ".into()));
        let r = m.settings.search(&[]);
        assert!(!r.active && !r.dimmed(Section::General));
    }

    #[test]
    fn a_shortcut_in_use_is_a_conflict_until_replaced() {
        let mut m = loaded();
        m.keymap = Keymap::new(crate::keymap::Platform::Other);
        let chord = |c: &str| Chord::parse(c).unwrap();
        let capture = |m: &mut AppModel, c: &str| {
            act(
                m,
                SettingsAction::Capture {
                    action: Action::Palette,
                    chord: Some(chord(c)),
                },
            )
        };
        capture(&mut m, "ctrl+shift+b");
        let kb = &m.settings.keybindings;
        let c = kb.conflict.expect("a conflict");
        assert_eq!(c.used_by, Action::ViewInspector);
        assert_eq!(c.used_by.title(), "Show or hide the inspector");
        assert_eq!(
            kb.shown(&m.keymap, Action::Palette),
            Some(chord("ctrl+shift+b"))
        );
        assert!(kb.is_changed(&m.keymap, Action::Palette));
        assert_eq!(
            m.keymap.chord(Action::Palette),
            Some(chord("ctrl+k")),
            "waits"
        );
        act(&mut m, SettingsAction::ReplaceShortcut);
        assert!(m.settings.keybindings.conflict.is_none());
        assert_eq!(
            m.keymap.chords(Action::Palette),
            [chord("ctrl+shift+b"), chord("ctrl+shift+p")]
        );
        assert!(m.keymap.chords(Action::ViewInspector).is_empty());
        act(&mut m, SettingsAction::ResetShortcut(Action::Palette));
        assert!(m.keymap.is_default(Action::Palette));
        capture(&mut m, "ctrl+j");
        assert_eq!(m.keymap.chord(Action::Palette), Some(chord("ctrl+j")));
        act(&mut m, SettingsAction::ResetAllShortcuts);
        act(&mut m, SettingsAction::Confirm);
        assert_eq!(m.keymap, Keymap::new(crate::keymap::Platform::Other));
    }

    #[test]
    fn a_theme_shows_at_once_and_goes_back_when_ui_toml_cannot_be_written() {
        let mut m = loaded();
        let fx = act(&mut m, SettingsAction::Theme("low-light".into()));
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::Prefs {
                theme: Some("low-light".into()),
                show_thinking: None
            })]
        );
        assert_eq!(m.settings.theme, "low-light");
        out(&mut m, SettingsOutcome::Prefs(Err("read-only".into())));
        assert_eq!(m.settings.theme, "low-dark");
        assert_eq!(m.settings.error.as_deref(), Some("read-only"));
    }

    #[test]
    fn keys_are_saved_then_tested_and_the_row_closes_when_the_key_works() {
        let mut m = loaded();
        act(&mut m, SettingsAction::EditKey("openai".into()));
        act(&mut m, SettingsAction::KeyDraft(ApiKey::new(" sk-1 \n")));
        let fx = act(&mut m, SettingsAction::SaveKey);
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::SaveKey {
                provider: "openai".into(),
                key: ApiKey::new("sk-1")
            })]
        );
        assert!(!format!("{:?}", m.settings).contains("sk-1"));
        let fx = out(
            &mut m,
            SettingsOutcome::KeySaved {
                provider: "openai".into(),
                result: Ok(()),
            },
        );
        assert_eq!(
            fx,
            [
                Effect::Settings(SettingsEffect::LoadKeys),
                Effect::Settings(SettingsEffect::TestKey("openai".into()))
            ]
        );
        out(
            &mut m,
            SettingsOutcome::JobStarted {
                id: JobId(4),
                job: SettingsJob::KeyTest("openai".into()),
            },
        );
        m.apply(AppAction::Host(low_types::AppEvent::Job {
            id: JobId(4),
            event: JobEvent::Finished {
                ok: true,
                message: "The key works".into(),
                data: Some(json!({"provider": "openai", "check": "works", "models": ["gpt-x"]})),
            },
        }));
        assert!(m.settings.key_edit.is_none());
        assert_eq!(m.settings.cloud_models["openai"], ["gpt-x"]);
        assert!(
            m.settings
                .model_choices()
                .contains(&"openai/gpt-x".to_string())
        );
    }

    #[test]
    fn providers_list_keyed_then_running_then_custom_servers() {
        let mut m = loaded();
        m.settings.keys = vec![
            KeyRow {
                provider: "anthropic".into(),
                from: KeyFrom::Keychain,
                checked: None,
            },
            KeyRow {
                provider: "lab".into(),
                from: KeyFrom::Missing,
                checked: None,
            },
        ];
        let fx = act(&mut m, SettingsAction::Section(Section::Providers));
        assert_eq!(
            fx,
            [
                Effect::Settings(SettingsEffect::ListModels("ollama".into())),
                Effect::Settings(SettingsEffect::ListModels("lab".into())),
            ]
        );
        m.settings.servers.insert(
            "ollama".into(),
            Server::Reachable {
                models: vec!["a".into(), "b".into()],
                address: Some("http://127.0.0.1:11434/v1".into()),
            },
        );
        m.settings
            .servers
            .insert("lab".into(), Server::Unreachable("refused".into()));
        let rows = m.settings.providers();
        let lines: Vec<String> = rows.iter().map(|r| m.settings.status_line(r)).collect();
        assert_eq!(
            lines,
            [
                "Key in the keychain",
                "127.0.0.1:11434 · running · 2 models",
                "http://x:1/v1 · not reachable"
            ]
        );
    }

    #[test]
    fn the_port_and_default_effort_go_back_to_their_defaults_by_leaving_the_file() {
        let mut m = loaded();
        assert!(!m.settings.port_is_fixed());
        act(&mut m, SettingsAction::PortFixed(true));
        assert!(m.settings.port_is_fixed());
        act(
            &mut m,
            SettingsAction::Set {
                key: "local.port".into(),
                value: json!(8080),
            },
        );
        assert_eq!(m.settings.port_automatic_reason(), None);
        let fx = act(&mut m, SettingsAction::PortFixed(false));
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::Unset("local.port".into()))]
        );
        assert!(!m.settings.port_is_fixed());
        let effort = row_by_id("default_effort").unwrap();
        m.settings.config["default_effort"] = json!("high");
        assert_eq!(m.settings.choice_reason(effort, &EFFORTS[0]), None);
        let fx = act(
            &mut m,
            SettingsAction::Set {
                key: "default_effort".into(),
                value: Value::Null,
            },
        );
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::Unset(
                "default_effort".into()
            ))]
        );
        assert_eq!(m.settings.value("default_effort"), None);
    }

    #[test]
    fn a_changed_shortcut_is_written_to_the_keys_table() {
        let mut m = loaded();
        m.keymap = Keymap::new(crate::keymap::Platform::Other);
        let chord = |c: &str| Chord::parse(c).unwrap();
        let set_keys = |action: &str, chords: Option<Vec<&str>>| {
            Effect::Settings(SettingsEffect::SetKeys {
                action: action.into(),
                chords: chords.map(|c| c.into_iter().map(String::from).collect()),
            })
        };
        let fx = act(
            &mut m,
            SettingsAction::Capture {
                action: Action::Models,
                chord: Some(chord("ctrl+alt+m")),
            },
        );
        assert_eq!(fx, [set_keys("app.models", Some(vec!["ctrl+alt+m"]))]);
        assert_eq!(
            m.settings.value("keys"),
            Some(&json!({"app.models": ["ctrl+alt+m"]}))
        );
        // A conflict writes nothing until "Replace", which writes both actions.
        let fx = act(
            &mut m,
            SettingsAction::Capture {
                action: Action::ViewTerminal,
                chord: Some(chord("ctrl+b")),
            },
        );
        assert!(fx.is_empty());
        let fx = act(&mut m, SettingsAction::ReplaceShortcut);
        assert_eq!(
            fx,
            [
                set_keys("view.sidebar", Some(vec![])),
                set_keys("view.terminal", Some(vec!["ctrl+b"])),
            ]
        );
        // Back to the default: the entry leaves `[keys]`.
        let fx = act(&mut m, SettingsAction::ResetShortcut(Action::Models));
        assert_eq!(fx, [set_keys("app.models", None)]);
        // A write that fails puts the keymap back as the file has it.
        let before = m.settings.confirmed["keys"].clone();
        out(
            &mut m,
            SettingsOutcome::Saved {
                key: "keys".into(),
                value: json!({}),
                result: Err("cannot write".into()),
            },
        );
        assert_eq!(m.keymap, Keymap::from_json(m.keymap.platform(), &before));
        assert_eq!(m.settings.error.as_deref(), Some("cannot write"));
        // "Reset all…" takes the table out whole.
        act(&mut m, SettingsAction::ResetAllShortcuts);
        let fx = act(&mut m, SettingsAction::Confirm);
        assert_eq!(fx, [Effect::Settings(SettingsEffect::Unset("keys".into()))]);
        // The keymap follows `[keys]` whenever Settings reads config.toml.
        out(
            &mut m,
            SettingsOutcome::Loaded(Box::new(Loaded {
                config: json!({"keys": {"app.palette": "ctrl+j", "turn.stop": []}}),
                ..Loaded::default()
            })),
        );
        assert_eq!(m.keymap.chord(Action::Palette), Some(chord("ctrl+j")));
        assert_eq!(m.keymap.chord(Action::StopTurn), None);
        assert!(m.keymap.is_default(Action::Models));
    }

    #[test]
    fn leaving_drops_a_typed_key_and_run_setup_again_opens_onboarding() {
        let mut m = loaded();
        act(&mut m, SettingsAction::EditKey("openai".into()));
        act(&mut m, SettingsAction::KeyDraft(ApiKey::new("sk-2")));
        act(&mut m, SettingsAction::Back);
        assert!(m.settings.key_edit.is_none());
        assert_eq!(m.route, Route::Workspace);
        act(&mut m, SettingsAction::RunSetupAgain);
        assert_eq!(m.route, Route::Onboarding(Step::Welcome));
    }

    // -----------------------------------------------------------------------------------
    // ChatGPT accounts

    const START: &str = "http://127.0.0.1:49153/auth/start?a=Qm8sLx2nVd0aYe";

    fn ada(state: SignInState, plan: bool) -> AccountInfo {
        AccountInfo {
            state,
            label: Some("ada@example.com".into()),
            email: Some("ada@example.com".into()),
            plan_usage: plan,
        }
    }
    fn job_event_of(m: &mut AppModel, id: u64, event: JobEvent) -> Vec<Effect> {
        m.apply(AppAction::Host(low_types::AppEvent::Job {
            id: JobId(id),
            event,
        }))
    }
    fn ended(ok: bool, message: &str, data: Option<Value>) -> JobEvent {
        JobEvent::Finished {
            ok,
            message: message.into(),
            data,
        }
    }
    fn signed_in(plan: bool, first_time: bool) -> Value {
        serde_json::to_value(SignInResult {
            provider: CHATGPT.into(),
            account: ada(SignInState::SignedIn, plan),
            first_time,
        })
        .unwrap()
    }
    fn chatgpt_row(state: SignInState, plan: bool) -> AccountRow {
        AccountRow {
            search_refused: Vec::new(),
            provider: CHATGPT.into(),
            account: ada(state, plan),
            stored: (state == SignInState::SignedIn).then_some(KeyFrom::Keychain),
        }
    }
    /// Settings with the built-in slot in this state.
    fn with_account(row: AccountRow) -> AppModel {
        let mut m = loaded();
        out(&mut m, SettingsOutcome::Accounts(vec![row]));
        m
    }
    fn start_sign_in(m: &mut AppModel, id: u64, consent: bool, fresh: bool) {
        let fx = act(
            m,
            SettingsAction::SignIn {
                provider: CHATGPT.into(),
                consent,
                fresh,
            },
        );
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::SignIn {
                provider: CHATGPT.into(),
                consent,
                fresh,
            })]
        );
        out(
            m,
            SettingsOutcome::JobStarted {
                id: JobId(id),
                job: SettingsJob::SignIn(CHATGPT.into()),
            },
        );
    }
    fn row_of(m: &AppModel, id: &str) -> ProviderRow {
        m.settings
            .providers()
            .into_iter()
            .find(|r| r.id() == id)
            .unwrap()
    }

    #[test]
    fn the_plan_card_shows_until_chatgpt_has_an_account_row() {
        let m = loaded();
        assert!(m.settings.plan_card());
        assert!(
            !m.settings
                .providers()
                .iter()
                .any(|r| matches!(r, ProviderRow::Account { .. }))
        );
        let m = with_account(chatgpt_row(SignInState::SignedIn, true));
        assert!(!m.settings.plan_card());
        let rows = m.settings.providers();
        assert!(matches!(&rows[0], ProviderRow::Account { id, .. } if id == CHATGPT));
        assert_eq!(rows[0].name(), "ChatGPT");
        assert_eq!(
            m.settings.status_line(&rows[0]),
            "Signed in as ada@example.com"
        );
        assert!(!m.settings.can_register_again(CHATGPT));
    }

    #[test]
    fn the_plan_cards_search_toggle_writes_its_setting_and_says_what_was_refused() {
        let mut m = with_account(chatgpt_row(SignInState::SignedIn, true));
        assert!(!m.settings.plan_search(CHATGPT), "off by default");
        assert_eq!(m.settings.plan_search_refused(CHATGPT), None);
        let fx = act(
            &mut m,
            SettingsAction::PlanSearch {
                provider: CHATGPT.into(),
                on: true,
            },
        );
        // The built-in slot gets its type first, as `hide` does.
        assert_eq!(
            fx,
            [
                Effect::Settings(SettingsEffect::Set {
                    key: "providers.chatgpt.type".into(),
                    value: json!("chatgpt"),
                }),
                Effect::Settings(SettingsEffect::Set {
                    key: "providers.chatgpt.web_search".into(),
                    value: json!(true),
                }),
            ]
        );
        assert!(m.settings.plan_search(CHATGPT), "shown at once");
        let fx = act(
            &mut m,
            SettingsAction::PlanSearch {
                provider: CHATGPT.into(),
                on: false,
            },
        );
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::Set {
                key: "providers.chatgpt.web_search".into(),
                value: json!(false),
            })]
        );
        let mut row = chatgpt_row(SignInState::SignedIn, true);
        row.search_refused = vec!["gpt-6-luna".into()];
        let m = with_account(row);
        assert_eq!(
            m.settings.plan_search_refused(CHATGPT).as_deref(),
            Some("ChatGPT plan: web search is not available for gpt-6-luna.")
        );
        assert_eq!(
            search_refused_line(&["a".into(), "b".into(), "c".into()]).as_deref(),
            Some("ChatGPT plan: web search is not available for a, b and c.")
        );
    }

    /// Each state of an account row says what the plan says.
    #[test]
    fn every_account_state_has_its_line() {
        let line = |row: AccountRow| {
            let m = with_account(row);
            m.settings.status_line(&row_of(&m, CHATGPT))
        };
        assert_eq!(
            line(chatgpt_row(SignInState::SignedIn, false)),
            "Signed in as ada@example.com, but ChatGPT plan use isn't enabled for LOW. Enable \
             it, or use an API key."
        );
        assert_eq!(
            line(chatgpt_row(SignInState::Expired, false)),
            "Your ChatGPT sign-in has expired or was disconnected. Sign in again."
        );
        assert_eq!(
            line(chatgpt_row(SignInState::SignedOut, false)),
            "Not signed in"
        );
        assert_eq!(line(chatgpt_row(SignInState::None, false)), "Not signed in");
        for state in [SignInState::Expired, SignInState::SignedOut] {
            let m = with_account(chatgpt_row(state, false));
            assert!(m.settings.can_register_again(CHATGPT), "{state:?}");
        }
        // Another slot is labelled with its id.
        let mut m = loaded();
        out(
            &mut m,
            SettingsOutcome::Accounts(vec![AccountRow {
                search_refused: Vec::new(),
                provider: "chatgpt-work".into(),
                account: AccountInfo {
                    label: Some("ada@work.example (chatgpt-work)".into()),
                    ..ada(SignInState::SignedIn, true)
                },
                stored: Some(KeyFrom::File),
            }]),
        );
        let row = row_of(&m, "chatgpt-work");
        assert_eq!(row.name(), "chatgpt-work");
        assert_eq!(
            m.settings.status_line(&row),
            "Signed in as ada@work.example (chatgpt-work)"
        );
        assert!(m.settings.plan_card(), "the built-in slot is still offered");
    }

    #[test]
    fn signing_in_opens_the_page_once_and_shows_the_account() {
        let mut m = loaded();
        start_sign_in(&mut m, 7, false, false);
        assert_eq!(m.settings.sign_ins[CHATGPT].job, Some(JobId(7)));
        // A second click starts nothing.
        assert!(
            act(
                &mut m,
                SettingsAction::SignIn {
                    provider: CHATGPT.into(),
                    consent: false,
                    fresh: false
                }
            )
            .is_empty()
        );
        let open = JobEvent::OpenUrl { url: START.into() };
        assert_eq!(
            job_event_of(&mut m, 7, open.clone()),
            [Effect::OpenUrl(START.into())]
        );
        assert!(job_event_of(&mut m, 7, open).is_empty(), "once per job");
        assert_eq!(
            act(&mut m, SettingsAction::OpenSignInAgain(CHATGPT.into())),
            [Effect::OpenUrl(START.into())]
        );
        let fx = job_event_of(
            &mut m,
            7,
            ended(
                true,
                "Signed in as ada@example.com",
                Some(signed_in(true, true)),
            ),
        );
        assert_eq!(fx, [Effect::Settings(SettingsEffect::LoadAccounts)]);
        assert!(m.plan_welcome, "the first time with plan use");
        assert!(m.settings.sign_ins.is_empty());
        assert_eq!(
            m.settings.status_line(&row_of(&m, CHATGPT)),
            "Signed in as ada@example.com"
        );
        // The reloaded rows list the plan's models for "Default model".
        let fx = out(
            &mut m,
            SettingsOutcome::Accounts(vec![chatgpt_row(SignInState::SignedIn, true)]),
        );
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::PlanModels(CHATGPT.into()))]
        );
        out(
            &mut m,
            SettingsOutcome::JobStarted {
                id: JobId(8),
                job: SettingsJob::PlanModels(CHATGPT.into()),
            },
        );
        job_event_of(
            &mut m,
            8,
            ended(
                true,
                "2 models",
                Some(
                    json!({"provider": "chatgpt", "models": [{"id": "gpt-6.2-sol"}], "default": 0}),
                ),
            ),
        );
        assert!(
            m.settings
                .model_choices()
                .contains(&"chatgpt/gpt-6.2-sol".to_string())
        );
        // "Manage usage" opens ChatGPT's usage settings.
        assert_eq!(
            act(&mut m, SettingsAction::ManageUsage),
            [Effect::OpenUrl(low_types::CHATGPT_USAGE_URL.into())]
        );
    }

    #[test]
    fn cancel_and_errors_on_the_account_row() {
        let mut m = loaded();
        start_sign_in(&mut m, 1, false, false);
        assert_eq!(
            act(&mut m, SettingsAction::CancelSignIn(CHATGPT.into())),
            [Effect::CancelJob(JobId(1))]
        );
        assert!(act(&mut m, SettingsAction::CancelSignIn(CHATGPT.into())).is_empty());
        assert!(job_event_of(&mut m, 1, JobEvent::OpenUrl { url: START.into() }).is_empty());
        job_event_of(&mut m, 1, ended(false, "Cancelled.", None));
        assert!(m.settings.sign_ins.is_empty());
        assert!(m.settings.account_notes.is_empty(), "nothing to say");
        // A timeout is said in the plan's words, and "Register again" is offered.
        let timeout = "Sign-in timed out. Try again. If the browser showed an error from \
                       OpenAI, choose Register again.";
        start_sign_in(&mut m, 2, false, false);
        job_event_of(&mut m, 2, ended(false, timeout, None));
        assert_eq!(
            m.settings.account_notes[CHATGPT],
            AccountNote {
                error: true,
                text: timeout.into()
            }
        );
        assert!(m.settings.can_register_again(CHATGPT));
        assert!(!m.plan_welcome);
        // "Register again" is a fresh registration, and clears the note.
        start_sign_in(&mut m, 3, false, true);
        assert!(m.settings.account_notes.is_empty());
        // A different account keeps the old one.
        let other = "You signed in as bo@example.com, but this account is ada@example.com. \
                     Nothing was changed. To add another account: `low auth login chatgpt \
                     --as <name>`.";
        job_event_of(&mut m, 3, ended(false, other, None));
        assert_eq!(m.settings.account_notes[CHATGPT].text, other);
        // A sign-in that could not start.
        start_sign_in(&mut m, 4, false, false);
        m.settings.sign_ins.clear();
        act(
            &mut m,
            SettingsAction::SignIn {
                provider: CHATGPT.into(),
                consent: false,
                fresh: false,
            },
        );
        out(
            &mut m,
            SettingsOutcome::JobFailed {
                job: SettingsJob::SignIn(CHATGPT.into()),
                error: "no browser".into(),
            },
        );
        assert!(m.settings.sign_ins.is_empty());
        assert_eq!(m.settings.account_notes[CHATGPT].text, "no browser");
    }

    #[test]
    fn plan_use_off_asks_for_consent_and_shows_no_welcome() {
        let mut m = with_account(chatgpt_row(SignInState::SignedIn, false));
        assert!(
            plan_models(&m.settings).is_empty(),
            "no models without plan use"
        );
        start_sign_in(&mut m, 1, true, false);
        job_event_of(&mut m, 1, ended(true, "ok", Some(signed_in(false, true))));
        assert!(!m.plan_welcome);
    }

    #[test]
    fn signing_out_keeps_the_row_and_says_when_openai_did_not_confirm() {
        let mut m = with_account(chatgpt_row(SignInState::SignedIn, true));
        m.settings
            .cloud_models
            .insert(CHATGPT.into(), vec!["gpt-6.2-sol".into()]);
        let fx = act(&mut m, SettingsAction::SignOut(CHATGPT.into()));
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::SignOut(CHATGPT.into()))]
        );
        assert!(act(&mut m, SettingsAction::SignOut(CHATGPT.into())).is_empty());
        assert_eq!(m.settings.status_line(&row_of(&m, CHATGPT)), "Signing out");
        out(
            &mut m,
            SettingsOutcome::JobStarted {
                id: JobId(5),
                job: SettingsJob::SignOut(CHATGPT.into()),
            },
        );
        let result = SignOutResult {
            provider: CHATGPT.into(),
            revoked: false,
            account: ada(SignInState::SignedOut, false),
        };
        let fx = job_event_of(
            &mut m,
            5,
            ended(
                true,
                "Signed out of ChatGPT",
                Some(serde_json::to_value(&result).unwrap()),
            ),
        );
        assert_eq!(fx, [Effect::Settings(SettingsEffect::LoadAccounts)]);
        assert!(m.settings.signing_out.is_empty());
        assert_eq!(
            m.settings.status_line(&row_of(&m, CHATGPT)),
            "Not signed in"
        );
        assert_eq!(
            m.settings.account_notes[CHATGPT],
            AccountNote {
                error: false,
                text: "Signed out on this computer. OpenAI did not confirm it; you can \
                       disconnect LOW in ChatGPT settings."
                    .into()
            }
        );
        assert!(!m.settings.cloud_models.contains_key(CHATGPT));
        assert!(m.settings.can_register_again(CHATGPT));
        // Confirmed: nothing more to say.
        let mut m = with_account(chatgpt_row(SignInState::SignedIn, true));
        act(&mut m, SettingsAction::SignOut(CHATGPT.into()));
        out(
            &mut m,
            SettingsOutcome::JobStarted {
                id: JobId(6),
                job: SettingsJob::SignOut(CHATGPT.into()),
            },
        );
        let result = SignOutResult {
            revoked: true,
            ..result
        };
        job_event_of(
            &mut m,
            6,
            ended(
                true,
                "Signed out",
                Some(serde_json::to_value(&result).unwrap()),
            ),
        );
        assert!(m.settings.account_notes.is_empty());
    }

    #[test]
    fn another_chatgpt_account_is_saved_as_its_slot_then_signed_in() {
        let mut m = with_account(chatgpt_row(SignInState::SignedIn, true));
        act(&mut m, SettingsAction::AddAccount);
        let problem = |m: &mut AppModel, name: &str| {
            act(m, SettingsAction::AccountName(name.into()));
            assert!(act(m, SettingsAction::SaveAccount).is_empty(), "{name}");
            m.settings.account_draft.as_ref().unwrap().error.clone()
        };
        assert_eq!(problem(&mut m, "  ").as_deref(), Some("Type a name."));
        assert_eq!(
            problem(&mut m, "my work").as_deref(),
            Some("Use letters, digits, - and _ only.")
        );
        for taken in ["chatgpt", "openai", "local", "lab"] {
            assert_eq!(
                problem(&mut m, taken),
                Some(format!("{taken} is taken already.")),
                "built in, or in [providers]"
            );
        }
        act(&mut m, SettingsAction::AccountName(" chatgpt-work ".into()));
        assert_eq!(m.settings.account_draft.as_ref().unwrap().error, None);
        let fx = act(&mut m, SettingsAction::SaveAccount);
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::Set {
                key: "providers.chatgpt-work.type".into(),
                value: json!("chatgpt"),
            })]
        );
        assert!(m.settings.account_draft.as_ref().unwrap().saving);
        assert!(act(&mut m, SettingsAction::SaveAccount).is_empty(), "once");
        // Written: the accounts are read again and that slot alone signs in.
        let fx = out(
            &mut m,
            SettingsOutcome::Saved {
                key: "providers.chatgpt-work.type".into(),
                value: json!("chatgpt"),
                result: Ok(()),
            },
        );
        assert_eq!(
            fx,
            [
                Effect::Settings(SettingsEffect::LoadAccounts),
                Effect::Settings(SettingsEffect::SignIn {
                    provider: "chatgpt-work".into(),
                    consent: false,
                    fresh: false,
                }),
            ]
        );
        assert!(m.settings.account_draft.is_none());
        assert!(m.settings.sign_ins.contains_key("chatgpt-work"));
        assert!(
            !m.settings.sign_ins.contains_key(CHATGPT),
            "the other account is left"
        );
        assert_eq!(
            m.settings.status_line(&row_of(&m, "chatgpt-work")),
            "Finish signing in in your browser."
        );
        // A write that fails says why in the row, and nothing signs in.
        let mut m = loaded();
        act(&mut m, SettingsAction::AddAccount);
        act(&mut m, SettingsAction::AccountName("chatgpt-home".into()));
        act(&mut m, SettingsAction::SaveAccount);
        let fx = out(
            &mut m,
            SettingsOutcome::Saved {
                key: "providers.chatgpt-home.type".into(),
                value: json!("chatgpt"),
                result: Err("config.toml is read-only".into()),
            },
        );
        assert!(fx.is_empty());
        let d = m.settings.account_draft.as_ref().unwrap();
        assert_eq!(d.error.as_deref(), Some("config.toml is read-only"));
        assert!(!d.saving);
        assert!(m.settings.sign_ins.is_empty());
        assert_eq!(m.settings.error, None, "said in the row, not the banner");
        // Cancel closes it.
        act(&mut m, SettingsAction::CancelAccount);
        assert!(m.settings.account_draft.is_none());
    }
    fn model_row(id: &str, group: &str, source: low_types::ModelRowSource) -> ModelRow {
        ModelRow {
            hint: None,
            id: id.into(),
            name: id.split_once('/').unwrap().1.into(),
            provider: id.split_once('/').unwrap().0.into(),
            group: group.into(),
            source,
            state: None,
            fit: None,
            read_tps: None,
        }
    }

    #[test]
    fn default_model_lists_the_models_to_choose_and_a_plan_that_could_not_be_read() {
        use low_types::ModelRowSource as S;
        let mut m = with_account(chatgpt_row(SignInState::SignedIn, true));
        let rows = vec![
            model_row("local/granite-4.2-3b", "Local models", S::Local),
            model_row("anthropic/claude-opus-5-5", "Anthropic", S::ApiKey),
        ];
        m.apply(AppAction::Done(Outcome::ModelRows(rows.clone())));
        let groups = m.settings.default_model_groups(&m.models.rows);
        let heads: Vec<&str> = groups.iter().map(|(g, _)| g.as_str()).collect();
        assert_eq!(heads, ["Local models", "Anthropic"]);
        // The plan's models are not among them: said, with Retry.
        let unread = m.settings.plans_unread(&m.models.rows, true);
        assert_eq!(
            unread,
            [(
                CHATGPT.to_string(),
                "ChatGPT plan · ada@example.com".to_string()
            )]
        );
        assert_eq!(
            plan_unread(&unread[0].1),
            "The models of ChatGPT plan · ada@example.com could not be read."
        );
        assert!(m.settings.plans_unread(&m.models.rows, false).is_empty());
        let fx = act(&mut m, SettingsAction::RetryPlanModels(CHATGPT.into()));
        assert_eq!(
            fx,
            [
                Effect::Settings(SettingsEffect::PlanModels(CHATGPT.into())),
                Effect::LoadModelRows
            ]
        );
        // The host lists them now.
        let mut with_plan = rows;
        with_plan.push(model_row(
            "chatgpt/gpt-6.2-sol",
            "ChatGPT plan · ada@example.com",
            S::ChatgptPlan,
        ));
        m.apply(AppAction::Done(Outcome::ModelRows(with_plan)));
        assert!(m.settings.plans_unread(&m.models.rows, true).is_empty());
        let groups = m.settings.default_model_groups(&m.models.rows);
        assert_eq!(groups[2].0, "ChatGPT plan · ada@example.com");
        assert_eq!(
            groups[2].1,
            [("chatgpt/gpt-6.2-sol".to_string(), "gpt-6.2-sol".to_string())]
        );
    }

    #[test]
    fn make_default_says_so_and_offers_the_session_on_screen() {
        let mut m = loaded();
        let fx = act(
            &mut m,
            SettingsAction::MakeDefault("local/granite-4.2-3b".into()),
        );
        let value = json!("local/granite-4.2-3b");
        assert_eq!(
            fx,
            [Effect::Settings(SettingsEffect::Set {
                key: "default_model".into(),
                value: value.clone()
            })]
        );
        // The session on screen uses another model.
        let id = low_types::SessionId("s1".into());
        m.open.push(crate::app::OpenRow {
            id: id.clone(),
            project: ProjectId("p".into()),
            model: "anthropic/claude-opus-5-5".into(),
            live: true,
            title: None,
            draft: false,
        });
        m.active = Some(id.clone());
        out(
            &mut m,
            SettingsOutcome::Saved {
                key: "default_model".into(),
                value,
                result: Ok(()),
            },
        );
        assert_eq!(
            m.models.default_model.as_deref(),
            Some("local/granite-4.2-3b")
        );
        let toast = m.toasts.back().cloned().unwrap();
        assert_eq!(
            toast.text,
            "granite-4.2-3b is the default for new sessions."
        );
        let action = toast.action.expect("Use in this session");
        assert_eq!(action.label, USE_IN_THIS_SESSION);
        let fx = m.apply(AppAction::Ui(action.then));
        assert_eq!(
            fx,
            [Effect::Request(Request::Slash {
                session: id,
                line: "/model local/granite-4.2-3b".into()
            })]
        );
    }

    #[test]
    fn a_check_for_updates_runs_once_per_click_and_only_with_an_address() {
        let mut m = loaded();
        assert_eq!(updates_reason(&m.settings), Some(UPDATES_REASON));
        assert!(
            act(&mut m, SettingsAction::CheckUpdates).is_empty(),
            "no address"
        );
        assert!(!m.settings.checking_updates);

        m.settings.facts.releases = true;
        assert_eq!(updates_reason(&m.settings), None);
        assert_eq!(
            act(&mut m, SettingsAction::CheckUpdates),
            [Effect::Settings(SettingsEffect::CheckUpdates)]
        );
        assert!(
            act(&mut m, SettingsAction::CheckUpdates).is_empty(),
            "one runs"
        );
        assert_eq!(updates_line(&m.settings), Some(("Checking…".into(), None)));
        let info = |latest: &str| UpdateInfo {
            current: "0.2.0".into(),
            latest: Some(latest.into()),
            url: Some("https://example.invalid/r".into()),
            install: None,
        };
        out(&mut m, SettingsOutcome::Updates(Ok(info("0.2.1"))));
        assert_eq!(
            updates_line(&m.settings),
            Some((
                "LOW 0.2.1 is available.".into(),
                Some("https://example.invalid/r".into())
            ))
        );
        act(&mut m, SettingsAction::CheckUpdates);
        out(&mut m, SettingsOutcome::Updates(Ok(info("0.2.0"))));
        assert_eq!(
            updates_line(&m.settings),
            Some(("LOW 0.2.0 is the latest version.".into(), None))
        );
        act(&mut m, SettingsAction::CheckUpdates);
        out(
            &mut m,
            SettingsOutcome::Updates(Err("the releases page answered 500".into())),
        );
        assert_eq!(
            updates_line(&m.settings),
            Some((
                "Could not check: the releases page answered 500".into(),
                None
            ))
        );
    }

    #[test]
    fn generals_update_row_is_a_button_with_no_schedule() {
        let row = row_by_id("app.check_updates").unwrap();
        assert_eq!(row.control, Control::Actions);
        assert_eq!(row.store, Store::None);
        assert_eq!(row.detail, Some(UPDATES_HELP));
        assert_eq!(
            UPDATES_HELP,
            "LOW asks its releases page only when you click."
        );
    }

    fn status(kind: low_types::SandboxKind, state: low_types::SandboxState) -> SandboxStatus {
        SandboxStatus {
            kind,
            state,
            ..SandboxStatus::default()
        }
    }

    #[test]
    fn the_allowlist_is_offered_only_where_the_sandbox_holds_commands_to_the_proxy() {
        use low_types::{SandboxKind as K, SandboxState as St};
        let net = row_by_id("sandbox.network").unwrap();
        assert_eq!(
            net.choices().iter().map(|c| c.label).collect::<Vec<_>>(),
            ["Off", "On", "Allowlist"]
        );
        let seatbelt = status(K::Seatbelt, St::Verified);
        let bwrap = status(K::Bwrap, St::Verified);
        let landlock = status(K::Landlock, St::Verified);
        let none = status(K::None, St::Unavailable);
        assert_eq!(allowlist_reason(Os::Mac, Some(&seatbelt)), None);
        assert_eq!(allowlist_reason(Os::Mac, None), None);
        assert_eq!(allowlist_reason(Os::Linux, Some(&bwrap)), None);
        assert_eq!(
            allowlist_reason(Os::Linux, Some(&landlock)),
            Some(words::ALLOWLIST_NEEDS_BWRAP)
        );
        assert_eq!(
            allowlist_reason(Os::Linux, Some(&none)),
            Some(words::ALLOWLIST_NEEDS_BWRAP)
        );
        assert_eq!(
            allowlist_reason(Os::Windows, None),
            Some(words::ALLOWLIST_NOT_ON_WINDOWS)
        );

        // Only the Allowlist choice of the network row has a reason.
        let mut m = loaded();
        m.settings.facts.sandbox = Some(landlock);
        let s = &m.settings;
        let [off, on, allow] = NET_MODES else {
            panic!("three modes")
        };
        assert_eq!(s.choice_reason_on(Os::Linux, net, off), None);
        assert_eq!(s.choice_reason_on(Os::Linux, net, on), None);
        assert_eq!(
            s.choice_reason_on(Os::Linux, net, allow).as_deref(),
            Some(words::ALLOWLIST_NEEDS_BWRAP)
        );
        // An old file's bool and the allowlist's string both read as a choice.
        assert_eq!(s.choice_index(net), Some(0));
        m.settings.config["sandbox"] = json!({"network": "allowlist"});
        assert_eq!(m.settings.choice_index(net), Some(2));
    }

    #[test]
    fn a_set_switch_writes_the_sets_in_their_order_and_keeps_unknown_names() {
        let list = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(sets_with(&[], "npm", true), ["npm"]);
        assert_eq!(sets_with(&list(&["npm"]), "rust", true), ["rust", "npm"]);
        assert_eq!(sets_with(&list(&["rust", "npm"]), "rust", false), ["npm"]);
        assert_eq!(
            sets_with(&list(&["mine", "GitHub"]), "go", true),
            ["go", "github", "mine"]
        );
        let github = ALLOW_SETS.iter().find(|s| s.name == "github").unwrap();
        assert_eq!(
            github.line(),
            "github.com, githubusercontent.com. GitHub can also receive data."
        );
        assert_eq!(ALLOW_SETS.len(), 8);
        let mut m = loaded();
        m.settings.config["sandbox"] = json!({"allow_sets": ["Rust"]});
        assert!(m.settings.set_is_on("rust") && !m.settings.set_is_on("npm"));
    }

    #[test]
    fn the_sandbox_lines_say_the_allowlist_the_readers_and_windows() {
        use low_types::{NetMode, SandboxKind as K, SandboxState as St};
        let mut st = status(K::Seatbelt, St::Verified);
        assert!(sandbox_lines(Os::Mac, Some(&st), 0, 0).is_empty());
        st.net = Some(NetMode::Allowlist);
        st.readers = Some("seatbelt".into());
        assert_eq!(
            sandbox_lines(Os::Mac, Some(&st), 2, 3),
            [
                "network allowlist (2 sets, 3 domains)",
                "Attached-file readers: seatbelt"
            ]
        );
        let windows = sandbox_lines(Os::Windows, None, 0, 0);
        assert_eq!(windows, [sandbox_none_on_windows()]);
        assert!(windows[0].contains("WSL 2"), "{windows:?}");
        // An unavailable sandbox's own reason and remedy say it.
        let none = status(K::None, St::Unavailable);
        assert!(sandbox_lines(Os::Windows, Some(&none), 0, 0).is_empty());
    }

    #[test]
    fn the_shell_rows_show_on_windows_only_and_rewind_says_its_bounds() {
        let windows = super::super::terminal::row("shell.windows").unwrap();
        let limit = super::super::terminal::row("shell.timeout_secs").unwrap();
        assert!(shown_on(windows, Os::Windows) && !shown_on(windows, Os::Mac));
        assert!(shown_on(limit, Os::Linux));
        assert_eq!(windows.applies, Applies::NextContext);
        assert_eq!(limit.applies, Applies::Now);

        let mut m = loaded();
        assert_eq!(
            m.settings.rewind_bounds(),
            "Not tracked in a project with more than 20,000 files that are not ignored, or \
             for a command whose scan takes over 1.5 s. A file over 2 MB is noted as changed \
             but not kept. Set in config.toml's [rewind]."
        );
        m.settings.config["rewind"] = json!({"max_files": 5000, "max_scan_ms": 3000});
        let b = m.settings.rewind_bounds();
        assert!(
            b.contains("than 5,000 files") && b.contains("over 3 s"),
            "{b}"
        );
    }
}
