//! The terminal's settings area as data (plan-tui-settings 5.2): its pages, the order of
//! the rows on each, the rows only the terminal has, and what a page shows and does.
//!
//! The terminal runs the apps' own reducer on an [`AppModel`]; this module turns that
//! model into display [`Item`]s for one [`Page`] ([`items`]), says everything about the
//! selected one ([`detail`], [`foot`]), and turns a key on an item into the reducer's
//! actions or into what the screen must do first ([`input`]: open an editor, ask, or ask
//! the embedder). The renderer in `low-tui` knows [`Kind`]s, not pages.
//!
//! Values are words only: the renderer adds the marks of a kind (`[x]` before a toggle's
//! value, `▾` after a choice's, `( … )` around a button's, `›` after a link), so `LOW_ASCII`
//! and the outlines need no second set of words.
//!
//! A page is one file: `pub(crate) fn items(m, t) -> Vec<Item>`, `detail` and `input`.
//! [`layout`] holds the order of every page's rows; a slot that starts with `+` is an item
//! the page makes itself (a block, a link, a fact that is not a row).

mod about;
mod advanced;
mod appearance;
mod context;
mod desktop;
mod general;
mod hooks;
mod keybindings;
mod local;
mod mcp;
mod models;
mod permissions;
mod projects;
mod providers;
mod rows;
mod skills;
mod usage;

pub use rows::{ROWS_TERMINAL, number_words, row_items, scope_file};

use super::action::{
    ApiKey, Effect, MemoryFile, StoreUsage, Swept, TerminalEffect, TerminalOutcome, UiAction,
};
use super::model::{AppModel, ModelsView};
use super::settings::{self, Row, Section};
use crate::keymap::Chord;
use crate::words;
use low_types::{Level, Op, PermissionMode, SessionId};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

// ---------------------------------------------------------------------------------------
// Pages
// ---------------------------------------------------------------------------------------

/// A page of the settings area: a section of Settings, or one of its two screens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    /// A section the apps' Settings have.
    Section(Section),
    Hooks,
    Skills,
    /// The rows that apply in the LOW app.
    DesktopApp,
    /// The model manager, full width.
    Models(ModelsView),
    /// The Usage screen, full width.
    Usage,
}

impl Default for Page {
    fn default() -> Self {
        Page::Section(Section::General)
    }
}

/// The navigation: the 14 sections, then the two screens.
pub const NAV: &[Page] = &[
    Page::Section(Section::General),
    Page::Section(Section::Appearance),
    Page::Section(Section::Providers),
    Page::Section(Section::LocalModels),
    Page::Section(Section::Permissions),
    Page::Section(Section::Mcp),
    Page::Hooks,
    Page::Skills,
    Page::Section(Section::Keybindings),
    Page::Section(Section::Context),
    Page::Section(Section::Projects),
    Page::DesktopApp,
    Page::Section(Section::Advanced),
    Page::Section(Section::About),
    Page::Models(ModelsView::Library),
    Page::Usage,
];

impl Page {
    /// The navigation's label and the breadcrumb's last part.
    pub fn title(self) -> &'static str {
        match self {
            Page::Section(s) => s.title(),
            Page::Hooks => words::HOOKS,
            Page::Skills => words::SKILLS,
            Page::DesktopApp => words::DESKTOP_APP,
            Page::Models(_) => words::MODEL_MANAGER,
            Page::Usage => words::USAGE,
        }
    }

    /// Its name in file names (`outline-<slug>.txt`, frames) and in `low settings SECTION`.
    pub fn slug(self) -> &'static str {
        match self {
            Page::Section(s) => match s {
                Section::General => "general",
                Section::Appearance => "appearance",
                Section::Providers => "providers",
                Section::LocalModels => "local-models",
                Section::Permissions => "permissions",
                Section::Mcp => "mcp-servers",
                Section::Keybindings => "keybindings",
                Section::Context => "context",
                Section::Projects => "projects",
                Section::Advanced => "advanced",
                Section::About => "about",
            },
            Page::Hooks => "hooks",
            Page::Skills => "skills",
            Page::DesktopApp => "desktop-app",
            Page::Models(_) => "model-manager",
            Page::Usage => "usage",
        }
    }

    /// The page a word names, as `/settings prov` and `low settings keys` take it: the
    /// start of a page's title or slug, ignoring case, or a short name (`mcp`, `keys`,
    /// `local`, `models`, `desktop`). `None` when the word names no page: the caller
    /// searches for it instead.
    pub fn find(word: &str) -> Option<Page> {
        let w = word.trim().to_lowercase();
        if w.is_empty() {
            return None;
        }
        let alias = match w.as_str() {
            "keys" | "shortcuts" => Some(Page::Section(Section::Keybindings)),
            "mcp" => Some(Page::Section(Section::Mcp)),
            "local" => Some(Page::Section(Section::LocalModels)),
            "models" | "manager" => Some(Page::Models(ModelsView::Library)),
            "desktop" | "app" => Some(Page::DesktopApp),
            _ => None,
        };
        alias.or_else(|| {
            NAV.iter()
                .copied()
                .find(|p| p.title().to_lowercase().starts_with(&w) || p.slug().starts_with(&w))
        })
    }

    /// The model manager and Usage: full width, no inspector, no stored rows.
    pub fn is_screen(self) -> bool {
        matches!(self, Page::Models(_) | Page::Usage)
    }
}

// ---------------------------------------------------------------------------------------
// Layouts
// ---------------------------------------------------------------------------------------

/// A group of a page: its heading (none for the rows at a page's top) and its slots in
/// order. A slot is a row id of [`settings::ROWS`] or [`ROWS_TERMINAL`], or, starting
/// with `+`, an item the page makes itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    pub heading: Option<&'static str>,
    pub slots: &'static [&'static str],
}

const fn g(heading: &'static str, slots: &'static [&'static str]) -> Group {
    Group {
        heading: Some(heading),
        slots,
    }
}

const fn top(slots: &'static [&'static str]) -> Group {
    Group {
        heading: None,
        slots,
    }
}

const GENERAL: &[Group] = &[
    g(
        words::THIS_TERMINAL,
        &["ui.frontend", "ui.mouse", "ui.intro", "ui.bell"],
    ),
    g(words::TOOLS, &["tools.web_search"]),
    g(
        settings::ATTACHED_FILES,
        &[
            "attachments.image_detail",
            "attachments.pdf",
            "attachments.strip_metadata",
            "attachments.max_file_mb",
            "attachments.keep_days",
            "attachments.storage",
        ],
    ),
    g(words::USAGE_HISTORY, &["usage.record", "+open-usage"]),
    g("The low command", &["general.low_command"]),
    g(words::UPDATES, &["app.check_updates"]),
];

const APPEARANCE: &[Group] = &[
    g("Theme", &["theme", "+themes-folder"]),
    g(words::REASONING, &["show_thinking", "ui.reasoning"]),
    g(words::MOTION, &["app.reduce_motion"]),
];

const PROVIDERS: &[Group] = &[
    top(&["+intro", "+providers", "+add-provider"]),
    g("Defaults", &["default_model", "default_effort"]),
    g(words::WHERE_KEYS, &["secrets.store"]),
    top(&["+saved-in-place"]),
];

const LOCAL: &[Group] = &[top(&[
    "local.server_binary",
    "local.keep_alive",
    "local.idle_minutes",
    "local.port",
    "local.gpu_headroom_mib",
    "local.models_folder",
    "local.hf_token",
    "+open-manager",
])];

const PERMISSIONS: &[Group] = &[
    g(words::THIS_SESSION_GROUP, &["+session-mode"]),
    g("Default mode", &["permissions.default_mode"]),
    g(
        "Sandbox",
        &[
            "sandbox.enabled",
            "sandbox.network",
            "sandbox.allow_sets",
            "sandbox.allow_domains",
            "sandbox.status",
        ],
    ),
    g(
        "Rules",
        &[
            "+rules-help",
            "permissions.allow",
            "permissions.ask",
            "permissions.deny",
        ],
    ),
    g("Folders LOW may also write to", &["permissions.add_dirs"]),
    g(words::ALLOW_EVERYTHING, &["+allow-everything"]),
    g("Always protected", &["permissions.protected"]),
];

const MCP: &[Group] = &[
    top(&["+intro", "+servers-of", "+servers"]),
    g(
        words::LIMITS,
        &[
            "mcp.max_tools_full",
            "mcp.max_tokens_full",
            "mcp.max_tools_lean",
            "mcp.max_tokens_lean",
            "mcp.idle_minutes",
        ],
    ),
    top(&["+foot"]),
];

const HOOKS: &[Group] = &[top(&["+intro", "+hooks", "+foot"])];

const SKILLS: &[Group] = &[top(&["+intro", "+skills", "+foot"])];

const KEYBINDINGS: &[Group] = &[top(&["+search", "+show", "+shortcuts", "+reset-all"])];

const CONTEXT: &[Group] = &[
    top(&[
        "context.auto_compact",
        "context.warn_pct",
        "context.compact_pct_local",
        "context.compact_pct_cloud",
        "context.max_read_secs_per_result",
        "context.cloud_result_cap",
        "context.cloud_max_tokens",
    ]),
    g(
        "Memory files",
        &["memory.files", "memory.budget_local", "memory.budget_cloud"],
    ),
    g(words::MEMORY_HERE, &["+memory-here"]),
    g("Prompt cache", &["cache.stable_ttl", "cache.tail_ttl"]),
    top(&["agent.narrate", "agent.max_steps"]),
];

const PROJECTS: &[Group] = &[top(&["+projects", "+add-project"])];

const DESKTOP: &[Group] = &[
    top(&["+intro"]),
    g(
        "Start",
        &["app.default_view", "app.on_start", "app.send_key"],
    ),
    g(
        "Notifications",
        &[
            "app.notify.finished",
            "app.notify.needs_user",
            "app.notify.failed",
            "app.notify.downloads",
            "app.notify.background_only",
            "app.notify.sound",
        ],
    ),
    g(
        words::LOOK,
        &[
            "ui.follow_system",
            "ui.theme_light",
            "ui.theme_dark",
            "app.density",
            "app.text_scale",
            "app.wide_transcript",
            "app.tool_steps",
            "app.wrap_code",
            "app.motion",
            "app.intro",
            "app.low_memory",
        ],
    ),
    g(words::REVIEW, &["app.editor"]),
    g(words::DRAWING, &["advanced.renderer"]),
];

const ADVANCED: &[Group] = &[
    g("Files", &["advanced.files"]),
    g("Engine", &["advanced.engine", "anthropic.fallbacks"]),
    g(
        words::SUB_AGENTS,
        &[
            "agents.enabled",
            "agents.local",
            "agents.parallel",
            "agents.local_parallel",
            "agents.max_steps",
            "agents.timeout_secs",
            "agents.max_tokens",
            "agents.turn_max_tokens",
            "agents.turn_timeout_secs",
            "agents.turn_max_cost_usd",
            "agents.tools",
        ],
    ),
    g(
        words::COMMANDS_GROUP,
        &[
            "shell.timeout_secs",
            "shell.max_timeout_secs",
            "shell.background_max",
            "shell.windows",
            "shell.path",
        ],
    ),
    g(words::REWIND_GROUP, &["rewind.commands"]),
    g("Diagnostics", &["advanced.diagnostics"]),
    g("Setup", &["advanced.setup"]),
];

const ABOUT: &[Group] = &[top(&[
    "+mark",
    "about.version",
    "about.updates",
    "about.license",
    "about.links",
    "about.privacy",
    "about.licences",
])];

/// The groups of a page, in order. The two screens have none: they are not rows.
pub fn layout(page: Page) -> &'static [Group] {
    match page {
        Page::Section(s) => match s {
            Section::General => GENERAL,
            Section::Appearance => APPEARANCE,
            Section::Providers => PROVIDERS,
            Section::LocalModels => LOCAL,
            Section::Permissions => PERMISSIONS,
            Section::Mcp => MCP,
            Section::Keybindings => KEYBINDINGS,
            Section::Context => CONTEXT,
            Section::Projects => PROJECTS,
            Section::Advanced => ADVANCED,
            Section::About => ABOUT,
        },
        Page::Hooks => HOOKS,
        Page::Skills => SKILLS,
        Page::DesktopApp => DESKTOP,
        Page::Models(_) | Page::Usage => &[],
    }
}

/// The page whose layout holds a row, for search's jump and `/settings warn_pct`.
pub fn page_of(row_id: &str) -> Option<Page> {
    NAV.iter()
        .copied()
        .find(|p| layout(*p).iter().any(|g| g.slots.contains(&row_id)))
}

/// A row of [`settings::ROWS`], then of [`ROWS_TERMINAL`], by id.
pub fn row(id: &str) -> Option<&'static Row> {
    settings::row_by_id(id).or_else(|| ROWS_TERMINAL.iter().find(|r| r.id == id))
}

// ---------------------------------------------------------------------------------------
// The terminal's own state
// ---------------------------------------------------------------------------------------

/// What the terminal's session is, for "This session" and the header.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionFacts {
    pub id: Option<SessionId>,
    /// "Fix flaky parser test".
    pub title: String,
    /// `provider/model`.
    pub model: String,
    pub mode: PermissionMode,
}

/// What the terminal keeps beside the [`AppModel`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerminalState {
    /// The page on screen.
    pub page: Page,
    /// Blocks and lists opened under their row (an MCP server's tools, a provider's
    /// models), by item id.
    pub open: BTreeSet<String>,
    /// The memory files LOW would read in this folder (`TerminalEffect::MemoryFiles`).
    pub memory: Vec<MemoryFile>,
    /// In how many projects Allow everything is confirmed; `None` until read.
    pub acks: Option<usize>,
    /// Attached files' storage; `None` until read.
    pub storage: Option<Result<StoreUsage, String>>,
    /// What the last clean-up removed, until the storage is read again.
    pub cleaned: Option<Result<Swept, String>>,
    /// The terminal's session; `None` in `low settings`.
    pub session: Option<SessionFacts>,
    /// The folder `low` runs in.
    pub cwd: Option<PathBuf>,
    /// The environment variables that decide a row for this run, as set: `NO_COLOR`,
    /// `LOW_TUI_MOUSE`, `LOW_INTRO`, `LOW_KEYCHAIN`, `HF_TOKEN`, a provider's key variable.
    pub env: BTreeMap<String, String>,
    /// The system the rows are for: the shell's rows and the sandbox's Windows line show on
    /// Windows only (plan-windows-shell). This one, unless a test says another.
    pub os: settings::Os,
    /// The local model loaded now and how many sub-agents its server runs beside the
    /// conversation (`low_core::local::agents_now`), for "On this computer"; `None` when
    /// none is loaded in this process.
    pub local_agents: Option<(String, u32)>,
}

impl TerminalState {
    /// The variables of [`TerminalState::env`] this process has.
    pub fn read_env() -> BTreeMap<String, String> {
        [
            "NO_COLOR",
            "LOW_TUI_MOUSE",
            "LOW_INTRO",
            "LOW_KEYCHAIN",
            "HF_TOKEN",
        ]
        .into_iter()
        .filter_map(|k| {
            let v = std::env::var(k).ok()?;
            (!v.is_empty()).then(|| (k.to_string(), v))
        })
        .collect()
    }

    /// The effects that read what a page shows besides Settings' load: storage on
    /// General, the memory files on Context, the confirmations on Permissions.
    pub fn reads(&self, page: Page) -> Vec<Effect> {
        let mut out = Vec::new();
        match page {
            Page::Section(Section::General) => {
                out.push(Effect::Terminal(TerminalEffect::Storage));
            }
            Page::Section(Section::Context) => {
                if let Some(cwd) = &self.cwd {
                    out.push(Effect::Terminal(TerminalEffect::MemoryFiles(cwd.clone())));
                }
            }
            Page::Section(Section::Permissions) => {
                out.push(Effect::Terminal(TerminalEffect::Acks));
            }
            // The user's skills (`AppHost::project` adds nothing here: the terminal's
            // project's skills come with the session's own list later).
            Page::Skills => out.push(Effect::LoadSkills(None)),
            _ => {}
        }
        out
    }
}

/// Apply what came of a [`TerminalEffect`] to the terminal's state (`Layers` goes to the
/// model: `low_view::app::reduce` takes it).
pub fn done(t: &mut TerminalState, o: &TerminalOutcome) {
    match o {
        TerminalOutcome::Layers(_) => {}
        TerminalOutcome::Storage(s) => t.storage = Some(s.clone()),
        TerminalOutcome::CleanedUp(s) => t.cleaned = Some(s.clone()),
        TerminalOutcome::MemoryFiles(f) => t.memory = f.clone(),
        TerminalOutcome::Acks(n) => t.acks = Some(*n),
        // The screen shows it as it arrives.
        TerminalOutcome::Doctor(_) => {}
    }
}

// ---------------------------------------------------------------------------------------
// Items
// ---------------------------------------------------------------------------------------

/// One line, or block of lines, of a page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    /// The row's id, or the page's own name for an item (`providers.anthropic`,
    /// `memory.files#LOW.md`). Unique on its page.
    pub id: String,
    pub kind: Kind,
    /// How far it is nested: list entries and a block's parts are 1.
    pub depth: u8,
    pub label: String,
    /// The value in words, without the marks of its kind.
    pub value: String,
    /// Who set the value, when not the file in scope: "this project", "--model",
    /// "NO_COLOR".
    pub tag: Option<String>,
    /// More lines under it: a block's facts, a button's state ("Checking…").
    pub lines: Vec<String>,
    pub marks: Marks,
    /// Why it cannot be changed here: drawn dim, the reason in the foot.
    pub disabled: Option<String>,
    /// Its letters, besides Enter.
    pub acts: Vec<Act>,
}

impl Item {
    /// The row of the tables this item shows, when it is one.
    pub fn row(&self) -> Option<&'static Row> {
        row(self.id.split('#').next().unwrap_or_default())
    }

    /// The cursor can stop on it.
    pub fn selectable(&self) -> bool {
        self.kind.selectable()
    }
}

/// What an item is, which is how it is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    /// A group's heading, in bold.
    Heading,
    /// Plain text: an intro, a note, an example.
    #[default]
    Text,
    /// A line across the top of the page: a failed write, a file that does not parse.
    Banner(Level),
    /// `[x] on`, `[ ] off`.
    Toggle(bool),
    /// A choice: the value and `▾`.
    Choice,
    /// One choice of a radio group, `(•)` when chosen.
    Radio(bool),
    Number,
    TextValue,
    Path,
    /// Never a value: where the key is kept.
    Secret,
    /// An entry of a list (a rule, a folder, a name); `x` removes it.
    Entry,
    /// "+ Add a rule…".
    AddEntry,
    Shortcut,
    /// `( Check now )`.
    Button,
    /// `›`: another page or screen.
    Link,
    /// Shown, not changed.
    Fact,
    /// A provider, a server, a project, a skill, a hook: a name line and lines under it,
    /// selected as one.
    Block,
    /// A bar: `None` while it cannot say how far.
    Progress(Option<f32>),
}

impl Kind {
    pub fn selectable(self) -> bool {
        !matches!(self, Kind::Heading | Kind::Text)
    }

    /// Its role in the outlines (`low_view::outline::ROLES`).
    pub fn role(self) -> &'static str {
        match self {
            Kind::Heading => "heading",
            Kind::Text | Kind::Fact => "text",
            Kind::Banner(Level::Error) => "alert",
            Kind::Banner(_) => "status",
            Kind::Toggle(_) => "toggle",
            Kind::Choice => "menu-button",
            Kind::Radio(_) => "radio",
            Kind::Number | Kind::TextValue | Kind::Path | Kind::Secret => "text-field",
            Kind::Entry => "item",
            Kind::AddEntry | Kind::Shortcut | Kind::Button | Kind::Link => "button",
            Kind::Block => "group",
            Kind::Progress(_) => "progress",
        }
    }
}

/// The marks at a row's end, and who set its value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    /// `●`: the value in effect differs from LOW's default.
    pub changed: bool,
    /// `~`: being saved.
    pub pending: bool,
    /// `✗`: the last write failed.
    pub failed: bool,
    pub source: Source,
}

/// Who set a value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Default,
    /// config.toml.
    User,
    /// `.low/settings.toml`.
    Project,
    /// `.low/settings.local.toml`.
    ProjectLocal,
    /// A command-line flag for this run: `--model`.
    Flag(String),
    /// An environment variable: `NO_COLOR`.
    Env(String),
    /// ui.toml (the theme, "Show reasoning" as last chosen).
    Prefs,
}

impl Source {
    /// The tag after a value, when someone other than the file in `scope` set it.
    pub fn tag(&self, scope: settings::Scope) -> Option<String> {
        use settings::Scope as S;
        match (self, scope) {
            (Source::Project, _) => Some(words::THIS_PROJECT.into()),
            (Source::ProjectLocal, S::User) => Some(words::SCOPE_LOCAL.into()),
            (Source::User, S::ProjectLocal) => Some(words::SCOPE_USER.into()),
            (Source::Flag(f) | Source::Env(f), _) => Some(f.clone()),
            _ => None,
        }
    }
}

/// A letter of an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Act {
    pub key: char,
    /// "Test", "Replace key", "Remove…".
    pub label: String,
    pub does: Does,
}

/// What a letter does, for the hints and for the rules of 2.4 (`x` removes, and asks).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    /// Changes or runs something here.
    Run,
    /// Removes or cancels; asks first when it deletes.
    Remove,
    /// Copies a path, an address or a command.
    Copy,
    /// Opens something outside LOW: the editor, the file manager, a page.
    Open,
    /// Goes to another page or screen.
    Go,
}

impl Act {
    pub fn new(key: char, label: impl Into<String>, does: Does) -> Act {
        Act {
            key,
            label: label.into(),
            does,
        }
    }
}

/// Everything about one item: the inspector at 100 columns and more, `i` below that.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail {
    pub title: String,
    pub help: String,
    /// "Value", "Default", "Range" or "Choices", "Stored in" or "Set by", "Yours",
    /// "Applies", in that order; a fact's second line has an empty name.
    pub facts: Vec<(String, String)>,
    pub acts: Vec<Act>,
    pub notes: Vec<String>,
}

/// The items of a page, in order: every heading, row, block and line of text.
pub fn items(m: &AppModel, t: &TerminalState, page: Page) -> Vec<Item> {
    let mut out = banners(m);
    out.extend(match page {
        Page::Section(s) => match s {
            Section::General => general::items(m, t),
            Section::Appearance => appearance::items(m, t),
            Section::Providers => providers::items(m, t),
            Section::LocalModels => local::items(m, t),
            Section::Permissions => permissions::items(m, t),
            Section::Mcp => mcp::items(m, t),
            Section::Keybindings => keybindings::items(m, t),
            Section::Context => context::items(m, t),
            Section::Projects => projects::items(m, t),
            Section::Advanced => advanced::items(m, t),
            Section::About => about::items(m, t),
        },
        Page::Hooks => hooks::items(m, t),
        Page::Skills => skills::items(m, t),
        Page::DesktopApp => desktop::items(m, t),
        Page::Models(_) => models::items(m, t),
        Page::Usage => usage::items(m, t),
    });
    out
}

/// The lines at a page's top: a write that failed, a file that does not parse, where the
/// screen writes in a project's scope.
fn banners(m: &AppModel) -> Vec<Item> {
    let s = &m.settings;
    let mut out = Vec::new();
    if let Some(e) = &s.parse_error {
        out.push(Item {
            id: "!parse".into(),
            kind: Kind::Banner(Level::Error),
            label: format!(
                "{} {}",
                words::fill(
                    words::DOES_NOT_PARSE,
                    &[("file", "config.toml"), ("error", e)]
                ),
                words::UNTIL_IT_READS
            ),
            ..Item::default()
        });
    }
    if let Some(e) = &s.error {
        out.push(Item {
            id: "!error".into(),
            kind: Kind::Banner(Level::Error),
            label: e.clone(),
            ..Item::default()
        });
    }
    if s.scope == settings::Scope::ProjectLocal {
        let file = s
            .layers
            .layer(settings::Scope::ProjectLocal)
            .map(|l| l.file.clone())
            .or_else(|| {
                s.layers
                    .folder
                    .as_ref()
                    .map(|f| format!("{f}/.low/settings.local.toml"))
            })
            .unwrap_or_default();
        out.push(Item {
            id: "!scope".into(),
            kind: Kind::Banner(Level::Info),
            label: words::fill(words::WRITING_TO, &[("file", &file)]),
            ..Item::default()
        });
    }
    out
}

/// Everything about an item, for the inspector and `i`.
pub fn detail(m: &AppModel, t: &TerminalState, item: &Item) -> Detail {
    match t.page {
        Page::Section(s) => match s {
            Section::General => general::detail(m, t, item),
            Section::Appearance => appearance::detail(m, t, item),
            Section::Providers => providers::detail(m, t, item),
            Section::LocalModels => local::detail(m, t, item),
            Section::Permissions => permissions::detail(m, t, item),
            Section::Mcp => mcp::detail(m, t, item),
            Section::Keybindings => keybindings::detail(m, t, item),
            Section::Context => context::detail(m, t, item),
            Section::Projects => projects::detail(m, t, item),
            Section::Advanced => advanced::detail(m, t, item),
            Section::About => about::detail(m, t, item),
        },
        Page::Hooks => hooks::detail(m, t, item),
        Page::Skills => skills::detail(m, t, item),
        Page::DesktopApp => desktop::detail(m, t, item),
        Page::Models(_) => models::detail(m, t, item),
        Page::Usage => usage::detail(m, t, item),
    }
}

/// The two lines of the foot at 72 to 99 columns: the help (the screen cuts it and adds
/// "i more"), then the facts in one line: "● Default 80 % · config.toml
/// [context] compact_pct_cloud · now".
pub fn foot(d: &Detail) -> (String, String) {
    let help = if d.help.is_empty() {
        d.notes.first().cloned().unwrap_or_default()
    } else {
        d.help.clone()
    };
    let fact = |name: &str| {
        d.facts
            .iter()
            .position(|(n, _)| n == name)
            .map(|i| (i, d.facts[i].1.clone()))
    };
    let mut parts = Vec::new();
    if let Some((_, v)) = fact(words::DEFAULT) {
        parts.push(format!("{} {v}", words::DEFAULT));
    }
    if let Some((i, file)) = fact(words::STORED_IN).or_else(|| fact(words::SET_BY)) {
        let key = d
            .facts
            .get(i + 2)
            .filter(|(n, _)| n.is_empty())
            .or_else(|| d.facts.get(i + 1).filter(|(n, _)| n.is_empty()))
            .map(|(_, k)| format!(" {k}"))
            .unwrap_or_default();
        parts.push(format!("{file}{key}"));
    }
    if let Some((_, v)) = fact(words::APPLIES) {
        let tag = settings::Applies::ALL
            .iter()
            .find(|a| a.words() == v)
            .map_or(v.clone(), |a| a.tag().to_string());
        parts.push(tag);
    }
    (help, parts.join(" · "))
}

// ---------------------------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------------------------

/// A key on an item, or what an editor or popup gave back.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// The item's main action.
    Enter,
    /// Switch a toggle or a checkbox.
    Space,
    /// `r`: back to the default (out of the file in scope).
    Reset,
    /// One of the item's letters.
    Act(char),
    /// A text, number or path field was saved with this text.
    Text(String),
    /// A secret field was saved.
    Secret(ApiKey),
    /// A form was saved: its fields' texts, and the secret field's key when it has one.
    Form {
        fields: Vec<String>,
        secret: Option<ApiKey>,
    },
    /// A choice popup's choice, by index.
    Pick(usize),
    /// A chord was captured (`None`: Backspace, no key at all).
    Chord(Option<Chord>),
    /// An editor or popup was left with Esc.
    Cancel,
}

/// What the screen does with an input.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Send these to the reducer (each as `AppAction::Ui`).
    Do(Vec<UiAction>),
    /// Open an editor on the item; its result comes back as an [`Input`].
    Edit(Editor),
    /// Ask first; `y` does `then`, any other key cancels.
    Confirm(Confirm),
    /// Ask the embedder or the host.
    Ask(Ask),
    /// Say this on the status line ("Already the default").
    Say(String),
    /// Show a text in a scrolling box: a log, a long note.
    Show {
        title: String,
        text: String,
    },
    Nothing,
}

impl Step {
    /// [`Step::Do`] with one Settings action.
    pub fn settings(a: settings::SettingsAction) -> Step {
        Step::Do(vec![UiAction::Settings(a)])
    }
}

/// An editor the screen opens on an item.
#[derive(Clone, Debug, PartialEq)]
pub enum Editor {
    /// A popup of choices: each a label and a note ("default"); `filter` puts a filter line
    /// on top (more than eight choices, the model picker).
    Choice {
        title: String,
        choices: Vec<(String, Option<String>)>,
        at: usize,
        filter: bool,
    },
    /// Digits only (and one `.` with `float`); ↑ ↓ one more or less, PgUp PgDn ten.
    Number {
        unit: &'static str,
        min: i64,
        max: i64,
        float: bool,
        text: String,
    },
    Text {
        placeholder: String,
        text: String,
    },
    /// A path, with Tab completion and `~`.
    Path {
        folder: bool,
        text: String,
    },
    /// One dot a character; the help names the store.
    Secret {
        help: String,
    },
    /// "Press keys": the next chord.
    Chord,
    /// Several fields, Tab between them.
    Form(Vec<Field>),
    /// "Add a model from Hugging Face" (`app::hf`): a dialog with the address field, what
    /// it is for and where to find one, and the address checked as it is typed. Enter
    /// looks it up; the screen keeps the dialog open until its files are listed.
    HfAddress {
        text: String,
    },
}

/// A field of a form.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Field {
    pub label: String,
    pub placeholder: String,
    pub text: String,
    /// Drawn as dots; its text comes back as the form's secret, never as a field.
    pub secret: bool,
}

/// A question before a change: `y` does `then`.
#[derive(Clone, Debug, PartialEq)]
pub struct Confirm {
    pub question: String,
    pub detail: Option<String>,
    pub then: Box<Step>,
}

/// What the screen asks of its embedder or of the host.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Open `file` in the editor, at `key`'s line when it has one (`low_core::settings::
    /// line_of`).
    Edit {
        file: String,
        key: Option<String>,
    },
    Copy(String),
    /// Open an address in the browser.
    Open(String),
    /// Show a file or folder in the file manager.
    Reveal(PathBuf),
    /// `low setup`'s questions, then back.
    Setup,
    /// An op to the terminal's session (`Op::SetMode`, `Op::SetModel`).
    Op(Op),
    /// Another page or screen.
    Go(Page),
    /// An effect for the host (`TerminalEffect::CleanUp`).
    Run(Effect),
    /// `low doctor`'s report, shown in a scrolling box when it arrives (Diagnostics ›
    /// View): the screen runs `TerminalEffect::Doctor`.
    Doctor,
}

/// What a key on an item does.
pub fn input(m: &AppModel, t: &mut TerminalState, item: &Item, input: Input) -> Step {
    if item.id == "!error" && input == Input::Enter {
        return Step::settings(settings::SettingsAction::DismissError);
    }
    let edit = input == Input::Act('e');
    let step = match t.page {
        Page::Section(s) => match s {
            Section::General => general::input(m, t, item, input),
            Section::Appearance => appearance::input(m, t, item, input),
            Section::Providers => providers::input(m, t, item, input),
            Section::LocalModels => local::input(m, t, item, input),
            Section::Permissions => permissions::input(m, t, item, input),
            Section::Mcp => mcp::input(m, t, item, input),
            Section::Keybindings => keybindings::input(m, t, item, input),
            Section::Context => context::input(m, t, item, input),
            Section::Projects => projects::input(m, t, item, input),
            Section::Advanced => advanced::input(m, t, item, input),
            Section::About => about::input(m, t, item, input),
        },
        Page::Hooks => hooks::input(m, t, item, input),
        Page::Skills => skills::input(m, t, item, input),
        Page::DesktopApp => desktop::input(m, t, item, input),
        Page::Models(_) => models::input(m, t, item, input),
        Page::Usage => usage::input(m, t, item, input),
    };
    // `e` opens the file in scope on every page that does not open it somewhere better.
    if edit && step == Step::Nothing && !t.page.is_screen() {
        return Step::Ask(Ask::Edit {
            file: scope_file(m).0,
            key: None,
        });
    }
    step
}

/// What is wrong with an editor's text, in the words of 4.4; `None` when it can be saved.
pub fn problem(editor: &Editor, text: &str) -> Option<String> {
    let text = text.trim();
    match editor {
        Editor::Number {
            min, max, float, ..
        } => {
            if *float {
                return match text.parse::<f64>() {
                    Ok(v) if v >= 0.0 && v.is_finite() => None,
                    _ => Some(words::SECONDS.into()),
                };
            }
            let range = || {
                if *max >= u32::MAX as i64 {
                    words::fill(words::WHOLE_NUMBER_UP, &[("n", &min.to_string())])
                } else {
                    words::fill(
                        words::WHOLE_NUMBER,
                        &[("n", &min.to_string()), ("m", &max.to_string())],
                    )
                }
            };
            match text.parse::<i64>() {
                Ok(v) if (*min..=*max).contains(&v) => None,
                _ => Some(range()),
            }
        }
        Editor::Text { .. } if text.is_empty() => None,
        Editor::Path { folder, .. } if !text.is_empty() => {
            let path = expand_home(text);
            if !path.exists() {
                Some(words::NO_FILE_THERE.into())
            } else if *folder && !path.is_dir() {
                Some(words::NOT_FOLDER.into())
            } else if !*folder && path.is_dir() {
                Some(words::IS_FOLDER.into())
            } else {
                None
            }
        }
        Editor::Chord => match Chord::parse(text) {
            Ok(_) => None,
            Err(_) => Some(words::NOT_CHORD.into()),
        },
        _ => None,
    }
}

/// `~/x` as a path in the home folder.
pub fn expand_home(text: &str) -> PathBuf {
    match (text.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ if text == "~" => std::env::var_os("HOME").map_or_else(|| text.into(), PathBuf::from),
        _ => PathBuf::from(text),
    }
}

// ---------------------------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------------------------

/// A search result: the item on its page.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub page: Page,
    pub item: Item,
    /// "Context › Warn at".
    pub path: String,
}

/// Every item of every page that `query` matches ([`settings::matches`]: each word typed
/// starts a word of the text), in the navigation's order. An item matches on its label,
/// its value, its row's help and choices, its config key, and its page's title.
pub fn search(m: &AppModel, t: &TerminalState, query: &str) -> Vec<Hit> {
    let mut out = Vec::new();
    for page in NAV.iter().copied().filter(|p| !p.is_screen()) {
        for item in items(m, t, page) {
            if !item.kind.selectable() || item.id.starts_with('!') {
                continue;
            }
            let mut text = format!("{} {} {}", page.title(), item.label, item.value);
            if let Some(r) = item.row() {
                text.push(' ');
                text.push_str(&r.words());
                for c in r.choices() {
                    text.push(' ');
                    text.push_str(c.label);
                }
                if let Some(k) = r.key() {
                    text.push(' ');
                    text.push_str(k);
                    text.push(' ');
                    text.push_str(&k.replace(['.', '_'], " "));
                }
            }
            if settings::matches(&text, query) {
                out.push(Hit {
                    path: format!("{} › {}", page.title(), item.label),
                    page,
                    item,
                });
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------
// Outlines
// ---------------------------------------------------------------------------------------

/// The page as an outline (`low_view::outline`'s grammar): one element a line, two spaces
/// a level, a role and a name. A button is named by its label on the button; an item's
/// letters are buttons nested under it.
pub fn outline(items: &[Item]) -> String {
    let mut out = String::new();
    for item in items {
        let name = match item.kind {
            Kind::Button if !item.value.is_empty() => &item.value,
            _ => &item.label,
        };
        out.push_str(&"  ".repeat(usize::from(item.depth)));
        out.push_str(item.kind.role());
        out.push(' ');
        out.push_str(name);
        out.push('\n');
        for a in &item.acts {
            out.push_str(&"  ".repeat(usize::from(item.depth) + 1));
            out.push_str("button ");
            out.push_str(&a.label);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests;
