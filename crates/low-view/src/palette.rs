//! The command palette's result list (ui-spec.md 6.6), as a pure function of what it
//! searches ([`Sources`]), the query and the step.
//!
//! - A query lists the groups Sessions, Actions, Commands, Projects and Settings, in that
//!   order, each ranked by the fuzzy scorer (`crate::fuzzy`) and cut to its limit
//!   (`[limits]` of the tokens); empty groups are left out. A query starting with `>`
//!   lists actions only, one starting with `/` commands only.
//! - The empty query lists "Recent" (the sessions used before the one on screen) and
//!   "Suggested" (a session that needs the user, then New session, the view switch,
//!   Changes, Local models and Settings).
//! - An action that needs a choice continues in the palette: [`Step`] names the step and
//!   its chip, and the list becomes its choices.
//! - When nothing matches, the one row is "Nothing matches 'xyz'".
//!
//! The catalog is the macOS app's (`LowModels/Palette`), so both apps list the same rows:
//! the same actions, titles, icons, conditions and settings. [`SETTINGS`] is the index of
//! single settings by their label (6.4), with the section each is in, for the palette and
//! for the search of Settings.

use crate::fuzzy;
use crate::keymap::{Action, Chord, Keymap};
use crate::tokens::Tokens;
use low_types::{PermissionMode, ProjectId, ReasoningLevel, SessionId, SessionStatus};

// ---------------------------------------------------------------------------------------
// Settings

/// A section of Settings (6.4), in the order of its navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Section {
    General,
    Appearance,
    Providers,
    LocalModels,
    Permissions,
    Mcp,
    Keybindings,
    Context,
    Projects,
    Advanced,
    About,
}

impl Section {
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

    /// Its icon in the navigation of Settings (a name of `[icons]`).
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
}

/// A single setting: the label of its row in 6.4 and the section it is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SettingLabel {
    pub section: Section,
    pub label: &'static str,
}

const fn setting(section: Section, label: &'static str) -> SettingLabel {
    SettingLabel { section, label }
}

/// The settings of 6.4 that have a row of their own, by section, with the row's label as
/// 6.4 writes it. Rows that are one per provider, project or action (Providers' keys,
/// Projects, Keybindings) and the card without a control ("Always protected") are not
/// single settings.
pub const SETTINGS: &[SettingLabel] = &[
    setting(Section::General, "Default view"),
    setting(Section::General, "When LOW starts"),
    setting(Section::General, "Send with"),
    setting(
        Section::General,
        "Notify when a session finishes / needs approval or asks / fails / a download finishes",
    ),
    setting(Section::General, "Only when LOW is in the background"),
    setting(Section::General, "Play a sound"),
    setting(Section::General, "The low command"),
    setting(Section::General, "Check for updates"),
    setting(Section::Appearance, "Theme"),
    setting(
        Section::Appearance,
        "Follow the system's light or dark setting",
    ),
    setting(Section::Appearance, "Density"),
    setting(Section::Appearance, "Text size"),
    setting(Section::Appearance, "Wide transcript"),
    setting(Section::Appearance, "Show reasoning"),
    setting(Section::Appearance, "Tool steps"),
    setting(Section::Appearance, "Wrap code"),
    setting(Section::Appearance, "Reduce motion"),
    setting(Section::Appearance, "Low-memory mode"),
    setting(Section::Providers, "Default model"),
    setting(Section::Providers, "Default effort"),
    setting(Section::LocalModels, "llama-server program"),
    setting(Section::LocalModels, "Keep models loaded"),
    setting(Section::LocalModels, "Port"),
    setting(Section::LocalModels, "Memory kept free for the system"),
    setting(Section::LocalModels, "Models folder"),
    setting(Section::LocalModels, "Hugging Face token"),
    setting(Section::Permissions, "Default mode"),
    setting(Section::Permissions, "Rules"),
    setting(Section::Permissions, "Folders LOW may also write to"),
    setting(Section::Context, "Compact automatically"),
    setting(Section::Context, "Warn at"),
    setting(Section::Context, "Compact at, local models"),
    setting(Section::Context, "Compact at, cloud models"),
    setting(Section::Context, "Longest tool result, local models"),
    setting(Section::Context, "Longest tool result, cloud models"),
    setting(Section::Context, "Largest window for cloud models"),
    setting(Section::Context, "Memory files"),
    setting(Section::Context, "Memory budget, local / cloud"),
    // The renderer exists only in the egui app.
    setting(Section::Advanced, "Renderer"),
    setting(Section::Advanced, "Files"),
    setting(Section::Advanced, "Engine"),
    setting(
        Section::Advanced,
        "Fall back to another Claude model after a refusal",
    ),
    setting(Section::Advanced, "Diagnostics"),
    setting(Section::Advanced, "Setup"),
];

/// The settings of [`SETTINGS`] that 6.4 writes as one line but the Settings pages show as
/// several rows (`low_view::app::settings::ROWS`): the label, and the ids of its rows.
pub const SETTING_COMPOSITES: &[(SettingLabel, &[&str])] = &[
    (
        setting(
            Section::General,
            "Notify when a session finishes / needs approval or asks / fails / a download finishes",
        ),
        &[
            "app.notify.finished",
            "app.notify.needs_user",
            "app.notify.failed",
            "app.notify.downloads",
        ],
    ),
    (
        setting(Section::Permissions, "Rules"),
        &["permissions.allow", "permissions.ask", "permissions.deny"],
    ),
    (
        setting(Section::Context, "Memory budget, local / cloud"),
        &["memory.budget_local", "memory.budget_cloud"],
    ),
];

// ---------------------------------------------------------------------------------------
// What a row does

/// An action that continues in the palette with a choice; its chip names the step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// "Change model": the models.
    Model,
    /// "Set effort": the reasoning levels of the effort picker (5.17).
    Effort,
    /// "Set mode": the permission modes.
    Mode,
    /// "Switch theme": the themes, each previewed while it is the current row.
    Theme,
    /// "Text size": the six steps.
    TextSize,
    /// "New session in a chosen project": the projects.
    Project,
}

impl Step {
    /// The chip in the input that names the step, and the head of its choices.
    pub fn chip(self) -> &'static str {
        match self {
            Step::Model => "Model",
            Step::Effort => "Effort",
            Step::Mode => "Mode",
            Step::Theme => "Theme",
            Step::TextSize => "Text size",
            Step::Project => "Project",
        }
    }

    /// The icon of its choices.
    pub fn icon(self) -> &'static str {
        match self {
            Step::Model => "chip",
            Step::Effort => "thought",
            Step::Mode => "shield",
            Step::Theme => "contrast",
            Step::TextSize => "eye",
            Step::Project => "folder",
        }
    }
}

/// A choice of a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// `provider/model`.
    Model(String),
    /// `None`: the model's default.
    Effort(Option<ReasoningLevel>),
    Mode(PermissionMode),
    Theme(String),
    /// Percent: one of the steps of `[text_scale]`.
    TextSize(u16),
    Project(ProjectId),
}

/// An action of the palette beyond the keyboard map (6.6) that needs no choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Extra {
    /// "Change density": comfortable and compact in turn.
    ToggleDensity,
    AddProject,
    Compact,
    Clear,
    /// Opens the rewind dialog (6.10) on the last turn.
    RewindLastTurn,
    CopyResumeCommand,
    Rename,
    Archive,
    CheckForUpdates,
    RestartEngine,
    /// Each section of Settings.
    OpenSettings(Section),
}

/// What running a row does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Show the session.
    Session {
        project: ProjectId,
        id: SessionId,
    },
    /// An action of the keyboard map.
    Action(Action),
    Extra(Extra),
    /// Continue with a choice.
    Step(Step),
    Choice(Choice),
    /// A slash command, run in the session on screen.
    Command(&'static str),
    /// One of the user's own commands (`<config>/commands`, a trusted folder's
    /// `.low/commands`), by its name with the slash, run in the session on screen.
    UserCommand(String),
    /// Start a session in the project.
    Project(ProjectId),
    /// Open the setting's section with its row highlighted.
    Setting(SettingLabel),
}

/// What sits at the right of a row: the action's shortcut as keycaps, or a command's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hint {
    None,
    Keys(Chord),
    Command(&'static str),
}

/// One row of the palette.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub target: Target,
    pub title: String,
    /// The matched characters of the title (counted in `char`s), drawn in `accent`.
    pub matched: Vec<usize>,
    pub subtitle: Option<String>,
    /// A name of `[icons]`.
    pub icon: &'static str,
    pub hint: Hint,
    /// The title is a command's name, in the code face.
    pub mono: bool,
    /// The fuzzy score (0 in the lists of the empty query).
    pub score: i64,
}

/// The groups of the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Recent,
    Suggested,
    Sessions,
    Actions,
    Commands,
    Projects,
    Settings,
    /// The choices of a step.
    Choices(Step),
}

impl Group {
    /// The group's head: its name, or the step's.
    pub fn head(self) -> &'static str {
        match self {
            Group::Recent => "Recent",
            Group::Suggested => "Suggested",
            Group::Sessions => "Sessions",
            Group::Actions => "Actions",
            Group::Commands => "Commands",
            Group::Projects => "Projects",
            Group::Settings => "Settings",
            Group::Choices(step) => step.chip(),
        }
    }
}

/// A group and its rows.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub group: Group,
    pub rows: Vec<Row>,
}

/// The palette's list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Results {
    /// The groups with rows, in order.
    pub parts: Vec<Part>,
    /// "Nothing matches 'xyz'": the one row shown when no group has any.
    pub nothing: Option<String>,
}

impl Results {
    /// Every row, in order: the current row is an index into these.
    pub fn rows(&self) -> impl Iterator<Item = &Row> {
        self.parts.iter().flat_map(|p| p.rows.iter())
    }

    pub fn len(&self) -> usize {
        self.parts.iter().map(|p| p.rows.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn row(&self, i: usize) -> Option<&Row> {
        self.rows().nth(i)
    }

    /// The titles of each group, in order.
    pub fn outline(&self) -> Vec<(Group, Vec<&str>)> {
        self.parts
            .iter()
            .map(|p| (p.group, p.rows.iter().map(|r| r.title.as_str()).collect()))
            .collect()
    }
}

/// The row after moving `by` rows from `current` in a list of `len`: Up and Down wrap
/// (`wrap`), a page stops at either end.
pub fn moved(current: usize, len: usize, by: isize, wrap: bool) -> usize {
    if len == 0 {
        return 0;
    }
    let n = len as isize;
    let next = current.min(len - 1) as isize + by;
    if wrap {
        next.rem_euclid(n) as usize
    } else {
        next.clamp(0, n - 1) as usize
    }
}

// ---------------------------------------------------------------------------------------
// What it searches

/// A session the palette can find.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionInfo<'a> {
    pub id: &'a SessionId,
    pub project: &'a ProjectId,
    pub title: String,
    pub project_name: &'a str,
    pub status: SessionStatus,
}

/// A project the palette can find.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectInfo<'a> {
    pub id: &'a ProjectId,
    pub name: &'a str,
    /// Its folder, shown under the name.
    pub path: String,
}

/// Everything the palette searches.
#[derive(Clone, Debug)]
pub struct Sources<'a> {
    /// Every session, in the sidebar's order.
    pub sessions: Vec<SessionInfo<'a>>,
    /// Sessions by recent use, the most recent first.
    pub recent: Vec<&'a SessionId>,
    /// The session on screen.
    pub current: Option<&'a SessionId>,
    pub projects: Vec<ProjectInfo<'a>>,
    pub keymap: &'a Keymap,
    /// `(name, arguments, description)`: `slash::COMMANDS`.
    pub commands: &'a [(&'static str, &'static str, &'static str)],
    /// `(name, description)`: the session on screen's own commands, listed after
    /// `commands`; a name the built-in ones have is left out.
    pub user_commands: Vec<(&'a str, &'a str)>,
    /// The models "Change model" offers; without any it is left out.
    pub models: Vec<&'a str>,
    /// The themes "Switch theme" offers.
    pub themes: Vec<&'a str>,
    /// The `auto` permission mode may be chosen.
    pub auto_allowed: bool,
    /// The efforts the session on screen's model takes: "Set effort" offers Default and
    /// these. `None` when that is not known: every level.
    pub efforts: Option<crate::app::EffortSet>,
}

impl Sources<'_> {
    fn session(&self, id: &SessionId) -> Option<&SessionInfo<'_>> {
        self.sessions.iter().find(|s| s.id == id)
    }

    fn current_status(&self) -> Option<SessionStatus> {
        self.current.and_then(|c| self.session(c)).map(|s| s.status)
    }

    /// Whether an action that needs this can run now.
    fn allows(&self, need: Need) -> bool {
        match need {
            Need::Nothing => true,
            Need::Session => self.current.is_some(),
            Need::Turn => self.current_status().is_some_and(SessionStatus::is_active),
            Need::Approval => self.current_status() == Some(SessionStatus::NeedsApproval),
            Need::Waiting => self
                .sessions
                .iter()
                .any(|s| Some(s.id) != self.current && s.status.needs_user()),
        }
    }
}

/// The word of a session's state (ui-spec.md 5.9).
pub fn state_word(status: SessionStatus) -> &'static str {
    match status {
        SessionStatus::Idle => "Idle",
        SessionStatus::Starting => "Starting",
        SessionStatus::Running => "Working",
        SessionStatus::NeedsApproval => "Needs approval",
        SessionStatus::Asked => "Asked a question",
        SessionStatus::Failed => "Failed",
        SessionStatus::Finished => "Finished",
        SessionStatus::Queued => "Queued",
    }
}

// ---------------------------------------------------------------------------------------
// The catalog of actions

/// What an action needs to be listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    Nothing,
    /// A session on screen.
    Session,
    /// A turn running in the session on screen.
    Turn,
    /// An approval waiting in the session on screen.
    Approval,
    /// Another session that needs the user.
    Waiting,
}

/// The actions of the keyboard map the palette offers, with their icons and needs: all of
/// 7.1 but the palette itself, the switcher (which needs Ctrl held) and "Session 1 to 9"
/// (which needs its number).
const KEYED: &[(Action, &str, Need)] = &[
    (Action::NewSession, "plus", Need::Nothing),
    (Action::NewSessionIn, "plus", Need::Nothing),
    (Action::ViewTerminal, "terminal", Need::Session),
    (Action::ViewSidebar, "sidebar", Need::Nothing),
    (Action::ViewInspector, "inspector", Need::Session),
    (Action::InspectorChanges, "diff", Need::Session),
    (Action::ShowAgents, "agents", Need::Session),
    (Action::SessionAbove, "arrow_up", Need::Nothing),
    (Action::SessionBelow, "arrow_down", Need::Nothing),
    (Action::NextAttention, "alert", Need::Waiting),
    (Action::SearchSessions, "search", Need::Nothing),
    (Action::Models, "chip", Need::Nothing),
    (Action::Usage, "usage", Need::Nothing),
    (Action::Settings, "settings", Need::Nothing),
    (Action::Shortcuts, "keyboard", Need::Nothing),
    (Action::NextPane, "chevron_right", Need::Nothing),
    (Action::PreviousPane, "chevron_left", Need::Nothing),
    (Action::ZoomIn, "eye", Need::Nothing),
    (Action::ZoomOut, "eye", Need::Nothing),
    (Action::ZoomReset, "eye", Need::Nothing),
    (Action::Quit, "close", Need::Nothing),
    (Action::ForkSession, "fork", Need::Session),
    (Action::FocusComposer, "chat", Need::Session),
    (Action::StopTurn, "stop", Need::Turn),
    (Action::CycleMode, "shield", Need::Session),
    (Action::ToggleReasoning, "thought", Need::Session),
    (Action::ToggleLastTool, "terminal", Need::Session),
    (Action::JumpToLatest, "arrow_down", Need::Session),
    (Action::PreviousMessage, "arrow_up", Need::Session),
    (Action::NextMessage, "arrow_down", Need::Session),
    (Action::CopyReply, "copy", Need::Session),
    (Action::Attach, "paperclip", Need::Session),
    (Action::GotoFiles, "paperclip", Need::Session),
    // A message can be waiting only while a turn runs.
    (Action::SendQueuedNow, "arrow_up", Need::Turn),
    (Action::AllowOnce, "check", Need::Approval),
    (Action::AllowAlways, "shield", Need::Approval),
    (Action::Deny, "close", Need::Approval),
];

/// The actions 6.6 lists after the keyboard map ("copy the last reply" is `reply.copy`):
/// title, icon, command hint, what it does, what it needs.
const MORE: &[(&str, &str, Option<&str>, Target, Need)] = &[
    (
        "Change model",
        "chip",
        None,
        Target::Step(Step::Model),
        Need::Session,
    ),
    (
        "Set effort",
        "thought",
        None,
        Target::Step(Step::Effort),
        Need::Session,
    ),
    (
        "Set mode",
        "shield",
        None,
        Target::Step(Step::Mode),
        Need::Session,
    ),
    (
        "Switch theme",
        "contrast",
        None,
        Target::Step(Step::Theme),
        Need::Nothing,
    ),
    (
        "Toggle compact density",
        "contrast",
        None,
        Target::Extra(Extra::ToggleDensity),
        Need::Nothing,
    ),
    (
        "Text size",
        "eye",
        None,
        Target::Step(Step::TextSize),
        Need::Nothing,
    ),
    (
        "Add a project…",
        "folder",
        None,
        Target::Extra(Extra::AddProject),
        Need::Nothing,
    ),
    (
        "Compact the conversation",
        "context",
        Some("/compact"),
        Target::Extra(Extra::Compact),
        Need::Session,
    ),
    (
        "Clear the conversation",
        "trash",
        Some("/clear"),
        Target::Extra(Extra::Clear),
        Need::Session,
    ),
    (
        "Rewind the last turn…",
        "undo",
        None,
        Target::Extra(Extra::RewindLastTurn),
        Need::Session,
    ),
    (
        "Copy the resume command",
        "copy",
        None,
        Target::Extra(Extra::CopyResumeCommand),
        Need::Session,
    ),
    (
        "Rename the session",
        "edit",
        None,
        Target::Extra(Extra::Rename),
        Need::Session,
    ),
    (
        "Archive the session",
        "archive",
        None,
        Target::Extra(Extra::Archive),
        Need::Session,
    ),
    (
        "Check for updates",
        "refresh",
        None,
        Target::Extra(Extra::CheckForUpdates),
        Need::Nothing,
    ),
    (
        "Restart the engine",
        "refresh",
        None,
        Target::Extra(Extra::RestartEngine),
        Need::Nothing,
    ),
];

// ---------------------------------------------------------------------------------------
// The list

/// The palette's list for what is typed in its input, in a step or not.
pub fn results(src: &Sources<'_>, query: &str, step: Option<Step>) -> Results {
    let q = query.trim();
    let limits = &Tokens::get().limits;
    let (parts, term) = if let Some(step) = step {
        let rows = ranked(choices(src, step), q, usize::MAX);
        (vec![(Group::Choices(step), rows)], q)
    } else if q.is_empty() {
        return start(src);
    } else if let Some(rest) = q.strip_prefix('>') {
        let t = rest.trim();
        let rows = ranked(actions(src), t, limits.palette_actions);
        (vec![(Group::Actions, rows)], t)
    } else if let Some(rest) = q.strip_prefix('/') {
        let rows = slash_commands(src, rest.trim(), limits.palette_commands);
        (vec![(Group::Commands, rows)], q)
    } else {
        let parts = vec![
            (
                Group::Sessions,
                ranked(sessions(src), q, limits.palette_sessions),
            ),
            (
                Group::Actions,
                ranked(actions(src), q, limits.palette_actions),
            ),
            (
                Group::Commands,
                ranked(commands(src), q, limits.palette_commands),
            ),
            (
                Group::Projects,
                ranked(projects(src), q, limits.palette_projects),
            ),
            (
                Group::Settings,
                ranked(settings(), q, limits.palette_settings),
            ),
        ];
        (parts, q)
    };
    let parts: Vec<Part> = parts
        .into_iter()
        .filter(|(_, rows)| !rows.is_empty())
        .map(|(group, rows)| Part { group, rows })
        .collect();
    let nothing =
        (parts.is_empty() && !term.is_empty()).then(|| format!("Nothing matches '{term}'"));
    Results { parts, nothing }
}

/// The rows that match `query`, best first (equal scores keep the given order), at most
/// `limit`, with their matched characters.
fn ranked(rows: Vec<Row>, query: &str, limit: usize) -> Vec<Row> {
    fuzzy::rank(query, rows, |r| r.title.as_str())
        .into_iter()
        .take(limit)
        .map(|r| Row {
            matched: r.found.positions,
            score: r.found.score,
            ..r.item
        })
        .collect()
}

fn row(target: Target, title: impl Into<String>, icon: &'static str) -> Row {
    Row {
        target,
        title: title.into(),
        matched: Vec::new(),
        subtitle: None,
        icon,
        hint: Hint::None,
        mono: false,
        score: 0,
    }
}

/// The empty query: "Recent" and "Suggested".
fn start(src: &Sources<'_>) -> Results {
    let limits = &Tokens::get().limits;
    let recent: Vec<Row> = src
        .recent
        .iter()
        .filter(|id| Some(**id) != src.current)
        .filter_map(|id| src.session(id))
        .take(limits.palette_sessions)
        .map(session_row)
        .collect();
    let mut suggested: Vec<Row> = src
        .sessions
        .iter()
        .find(|s| s.status.needs_user() && Some(s.id) != src.current)
        .map(session_row)
        .into_iter()
        .collect();
    let catalog = actions(src);
    for a in [
        Action::NewSession,
        Action::ViewTerminal,
        Action::InspectorChanges,
        Action::Models,
        Action::Settings,
    ] {
        if let Some(r) = catalog.iter().find(|r| r.target == Target::Action(a)) {
            suggested.push(r.clone());
        }
    }
    let parts = [(Group::Recent, recent), (Group::Suggested, suggested)]
        .into_iter()
        .filter(|(_, rows)| !rows.is_empty())
        .map(|(group, rows)| Part { group, rows })
        .collect();
    Results {
        parts,
        nothing: None,
    }
}

/// A session: its title, and under it its project and state ("dotfiles · finished").
fn session_row(s: &SessionInfo<'_>) -> Row {
    Row {
        subtitle: Some(format!(
            "{} · {}",
            s.project_name,
            state_word(s.status).to_lowercase()
        )),
        ..row(
            Target::Session {
                project: s.project.clone(),
                id: s.id.clone(),
            },
            s.title.clone(),
            "chat",
        )
    }
}

fn sessions(src: &Sources<'_>) -> Vec<Row> {
    src.sessions.iter().map(session_row).collect()
}

/// Every action that can run now: the keyboard map's, then those of 6.6, then each section
/// of Settings. An action whose step has no choices is left out.
fn actions(src: &Sources<'_>) -> Vec<Row> {
    let mut out: Vec<Row> = KEYED
        .iter()
        .filter(|(_, _, need)| src.allows(*need))
        .map(|&(a, icon, _)| Row {
            hint: src.keymap.chord(a).map_or(Hint::None, Hint::Keys),
            ..row(Target::Action(a), a.title(), icon)
        })
        .collect();
    for (title, icon, command, target, need) in MORE {
        let no_choices = matches!(target, Target::Step(s) if choices(src, *s).is_empty());
        if src.allows(*need) && !no_choices {
            out.push(Row {
                hint: command.map_or(Hint::None, Hint::Command),
                ..row(target.clone(), *title, icon)
            });
        }
    }
    for s in Section::ALL {
        out.push(row(
            Target::Extra(Extra::OpenSettings(s)),
            format!("Settings › {}", s.title()),
            s.icon(),
        ));
    }
    out
}

/// A slash command: its name in the code face, what it does under it.
fn command_row(name: &'static str, about: &'static str) -> Row {
    Row {
        subtitle: (!about.is_empty()).then(|| about.to_string()),
        mono: true,
        ..row(Target::Command(name), name, "terminal")
    }
}

/// The slash commands (`# note` is not one), matched by their names.
fn commands(src: &Sources<'_>) -> Vec<Row> {
    let builtin = src
        .commands
        .iter()
        .filter(|(name, _, _)| name.starts_with('/'));
    let mut rows: Vec<Row> = builtin
        .clone()
        .map(|&(name, _, about)| command_row(name, about))
        .collect();
    for &(name, about) in &src.user_commands {
        if !name.starts_with('/') || builtin.clone().any(|(n, _, _)| *n == name) {
            continue;
        }
        rows.push(Row {
            subtitle: (!about.is_empty()).then(|| about.to_string()),
            mono: true,
            ..row(Target::UserCommand(name.to_string()), name, "terminal")
        });
    }
    rows
}

/// After a leading `/`, the rest of the query matched against the names without their
/// slash, so `/` alone lists the commands in their order; the typed slash is highlighted
/// with the rest (as the macOS app does).
fn slash_commands(src: &Sources<'_>, rest: &str, limit: usize) -> Vec<Row> {
    let rows = commands(src);
    fuzzy::rank(rest, rows, |r| &r.title[1..])
        .into_iter()
        .take(limit)
        .map(|r| Row {
            matched: std::iter::once(0)
                .chain(r.found.positions.iter().map(|p| p + 1))
                .collect(),
            score: r.found.score,
            ..r.item
        })
        .collect()
}

fn projects(src: &Sources<'_>) -> Vec<Row> {
    src.projects
        .iter()
        .map(|p| Row {
            subtitle: Some(p.path.clone()),
            ..row(Target::Project(p.id.clone()), p.name, "folder")
        })
        .collect()
}

/// Single settings by their label, with their section under it.
fn settings() -> Vec<Row> {
    SETTINGS
        .iter()
        .map(|s| Row {
            subtitle: Some(format!("Settings · {}", s.section.title())),
            ..row(Target::Setting(*s), s.label, "settings")
        })
        .collect()
}

/// The modes of the mode picker with their descriptions (5.17).
pub(crate) const MODES: [(PermissionMode, &str, &str); 5] = [
    (
        PermissionMode::Plan,
        "Plan",
        "Read-only. LOW proposes, you decide.",
    ),
    (PermissionMode::Ask, "Ask", "Edits and commands ask first."),
    (
        PermissionMode::AcceptEdits,
        "Accept edits",
        "Edits inside the project run. Commands still ask.",
    ),
    (
        PermissionMode::Auto,
        "Auto",
        "Everything runs except high-risk actions.",
    ),
    (
        PermissionMode::AllowAll,
        "Allow everything",
        "Runs without asking, except what still stops or asks.",
    ),
];

/// The items of the effort picker (5.17).
pub(crate) const EFFORTS: [(Option<ReasoningLevel>, &str); 7] = [
    (None, "Default"),
    (Some(ReasoningLevel::Off), "Off"),
    (Some(ReasoningLevel::Low), "Low"),
    (Some(ReasoningLevel::Medium), "Medium"),
    (Some(ReasoningLevel::High), "High"),
    (Some(ReasoningLevel::XHigh), "Extra high"),
    (Some(ReasoningLevel::Max), "Max"),
];

/// The choices of a step, in their own order.
fn choices(src: &Sources<'_>, step: Step) -> Vec<Row> {
    let icon = step.icon();
    let choice = |c: Choice, title: &str| row(Target::Choice(c), title, icon);
    match step {
        Step::Model => src
            .models
            .iter()
            .map(|m| choice(Choice::Model(m.to_string()), m))
            .collect(),
        Step::Effort => EFFORTS
            .iter()
            .filter(|(level, _)| match (level, src.efforts) {
                (Some(l), Some(taken)) => taken.contains(*l),
                _ => true,
            })
            .map(|&(level, title)| choice(Choice::Effort(level), title))
            .collect(),
        Step::Mode => MODES
            .iter()
            .filter(|(mode, _, _)| *mode != PermissionMode::Auto || src.auto_allowed)
            .map(|&(mode, title, about)| Row {
                subtitle: Some(about.to_string()),
                ..choice(Choice::Mode(mode), title)
            })
            .collect(),
        Step::Theme => src
            .themes
            .iter()
            .map(|t| choice(Choice::Theme(t.to_string()), t))
            .collect(),
        Step::TextSize => Tokens::get()
            .text_scale
            .steps
            .iter()
            .map(|s| {
                let percent = (s * 100.0).round() as u16;
                choice(Choice::TextSize(percent), &format!("{percent} %"))
            })
            .collect(),
        Step::Project => src
            .projects
            .iter()
            .map(|p| Row {
                subtitle: Some(p.path.clone()),
                ..choice(Choice::Project(p.id.clone()), p.name)
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::Platform;
    use crate::slash::COMMANDS;

    /// The palette's settings and the Settings pages' rows cannot drift apart: every
    /// setting the palette finds is a row of `ROWS` in the same section, or one of the
    /// composites, whose rows all exist there.
    #[test]
    fn every_palette_setting_is_a_settings_row_or_a_listed_composite() {
        use crate::app::settings::ROWS;
        let row = |section: Section, label: &str| {
            ROWS.iter()
                .find(|r| r.label == label && r.section.title() == section.title())
        };
        for s in SETTINGS {
            let composite = SETTING_COMPOSITES.iter().find(|(c, _)| c == s);
            match composite {
                Some((_, ids)) => {
                    assert!(row(s.section, s.label).is_none(), "{}: also a row", s.label);
                    for id in *ids {
                        let r = ROWS.iter().find(|r| r.id == *id);
                        let r = r.unwrap_or_else(|| panic!("{}: no row {id}", s.label));
                        assert_eq!(r.section.title(), s.section.title(), "{id}");
                    }
                }
                None => assert!(
                    row(s.section, s.label).is_some(),
                    "{} ({}) is in the palette but no Settings row has it",
                    s.label,
                    s.section.title()
                ),
            }
        }
        for (c, _) in SETTING_COMPOSITES {
            assert!(SETTINGS.contains(c), "{}: not a palette setting", c.label);
        }
    }

    fn sid(s: &str) -> SessionId {
        SessionId(s.into())
    }
    fn pid(s: &str) -> ProjectId {
        ProjectId(s.into())
    }

    type FixtureSession = (
        SessionId,
        ProjectId,
        &'static str,
        &'static str,
        SessionStatus,
    );

    /// The fixture: three projects with sessions in several states, and four projects
    /// whose names start with "com", so the Projects group meets its limit.
    struct Fixture {
        sessions: Vec<FixtureSession>,
        projects: Vec<(ProjectId, &'static str)>,
        recent: Vec<SessionId>,
        keymap: Keymap,
        models: Vec<String>,
        user_commands: Vec<(&'static str, &'static str)>,
        themes: Vec<String>,
    }

    fn fixture() -> Fixture {
        use SessionStatus::*;
        let s = |id: &str, p: &str, name: &'static str, title: &'static str, st| {
            (sid(id), pid(p), name, title, st)
        };
        Fixture {
            sessions: vec![
                s(
                    "s1",
                    "api",
                    "api-server",
                    "Fix flaky parser test",
                    NeedsApproval,
                ),
                s(
                    "s2",
                    "api",
                    "api-server",
                    "Add retry to the fetch client",
                    Asked,
                ),
                s("s3", "api", "api-server", "Upgrade dependencies", Finished),
                s(
                    "s4",
                    "api",
                    "api-server",
                    "Document the config options",
                    Running,
                ),
                s(
                    "s5",
                    "notes",
                    "notes-site",
                    "Draft the 0.4 changelog",
                    Failed,
                ),
                s("s6", "notes", "notes-site", "Check for dead links", Idle),
                s("s7", "dot", "dotfiles", "Speed up zsh completion", Finished),
                s("s8", "dot", "dotfiles", "Compare shell prompts", Idle),
            ],
            projects: vec![
                (pid("api"), "api-server"),
                (pid("notes"), "notes-site"),
                (pid("dot"), "dotfiles"),
                (pid("c1"), "components"),
                (pid("c2"), "compiler"),
                (pid("c3"), "community-site"),
                (pid("c4"), "comfy"),
            ],
            recent: ["s1", "s3", "s7", "s5", "s6", "s2", "s4"]
                .into_iter()
                .map(sid)
                .collect(),
            keymap: Keymap::new(Platform::Other),
            models: vec![
                "local/granite-4.2-8b".into(),
                "anthropic/claude-opus-5-5".into(),
            ],
            themes: vec!["low-dark".into(), "low-light".into()],
            user_commands: Vec::new(),
        }
    }

    impl Fixture {
        fn sources(&self, current: Option<&str>) -> Sources<'_> {
            let current = current.map(|c| {
                self.sessions
                    .iter()
                    .map(|s| &s.0)
                    .find(|id| id.0 == c)
                    .unwrap()
            });
            Sources {
                sessions: self
                    .sessions
                    .iter()
                    .map(|(id, p, name, title, status)| SessionInfo {
                        id,
                        project: p,
                        title: title.to_string(),
                        project_name: name,
                        status: *status,
                    })
                    .collect(),
                recent: self.recent.iter().collect(),
                current,
                projects: self
                    .projects
                    .iter()
                    .map(|(id, name)| ProjectInfo {
                        id,
                        name,
                        path: format!("~/code/{name}"),
                    })
                    .collect(),
                keymap: &self.keymap,
                commands: COMMANDS,
                user_commands: self.user_commands.clone(),
                models: self.models.iter().map(String::as_str).collect(),
                themes: self.themes.iter().map(String::as_str).collect(),
                auto_allowed: false,
                efforts: None,
            }
        }
    }

    #[test]
    fn the_empty_query_lists_recent_and_suggested() {
        let f = fixture();
        let r = results(&f.sources(Some("s1")), "", None);
        assert_eq!(
            r.outline(),
            [
                (
                    Group::Recent,
                    vec![
                        "Upgrade dependencies",
                        "Speed up zsh completion",
                        "Draft the 0.4 changelog",
                        "Check for dead links",
                        "Add retry to the fetch client",
                    ]
                ),
                (
                    Group::Suggested,
                    vec![
                        "Add retry to the fetch client",
                        "New session",
                        "Rich or terminal view",
                        "Open the Review tab",
                        "Model manager",
                        "Settings",
                    ]
                ),
            ]
        );
        assert_eq!(r.nothing, None);
        let first = r.row(0).unwrap();
        assert_eq!(first.subtitle.as_deref(), Some("api-server · finished"));
        assert_eq!(
            first.target,
            Target::Session {
                project: pid("api"),
                id: sid("s3")
            }
        );
        assert_eq!(
            r.row(6).unwrap().hint,
            Hint::Keys(Chord::parse("ctrl+n").unwrap())
        );
    }

    #[test]
    fn com_lists_every_group_in_order_ranked_and_cut_to_its_limit() {
        let f = fixture();
        let r = results(&f.sources(Some("s1")), "com", None);
        assert_eq!(
            r.outline(),
            [
                (
                    Group::Sessions,
                    vec!["Compare shell prompts", "Speed up zsh completion"]
                ),
                (
                    Group::Actions,
                    vec![
                        "Compact the conversation",
                        "Go to the composer",
                        "Toggle compact density",
                        "Copy the resume command",
                        "Rich or terminal view",
                    ]
                ),
                (Group::Commands, vec!["/compact"]),
                (Group::Projects, vec!["comfy", "compiler", "components"]),
                (
                    Group::Settings,
                    vec![
                        "Compact automatically",
                        "Compact at, local models",
                        "Compact at, cloud models",
                    ]
                ),
            ]
        );
        // The matched letters, the subtitle and the right-hand hint of the mockup's rows.
        let row = |title: &str| r.rows().find(|x| x.title == title).unwrap();
        let zsh = row("Speed up zsh completion");
        assert_eq!(zsh.matched, [13, 14, 15]);
        assert_eq!(zsh.subtitle.as_deref(), Some("dotfiles · finished"));
        let compact = row("Compact the conversation");
        assert_eq!(compact.score, 2795);
        assert_eq!(compact.hint, Hint::Command("/compact"));
        assert_eq!(compact.icon, "context");
        let command = row("/compact");
        assert!(command.mono);
        assert_eq!(command.matched, [1, 2, 3]);
        assert_eq!(
            command.subtitle.as_deref(),
            Some("summarise the conversation to free context")
        );
        let setting = row("Compact automatically");
        assert_eq!(setting.matched, [0, 1, 2]);
        assert_eq!(setting.subtitle.as_deref(), Some("Settings · Context"));
        assert_eq!(row("comfy").subtitle.as_deref(), Some("~/code/comfy"));
        assert_eq!(
            row("Go to the composer").hint,
            Hint::Keys(Chord::parse("ctrl+l").unwrap())
        );
    }

    #[test]
    fn a_query_after_the_angle_bracket_lists_only_actions() {
        let f = fixture();
        let r = results(&f.sources(Some("s1")), ">th", None);
        // More than eight actions match; the eight best are listed, equal scores in their
        // order.
        assert_eq!(
            r.outline(),
            [(
                Group::Actions,
                vec![
                    "Switch theme",
                    "Stop the turn",
                    "Fork this session",
                    "Go to the composer",
                    "Rename the session",
                    "Restart the engine",
                    "Open the Review tab",
                    "Copy the last reply",
                ]
            )]
        );
        assert_eq!(r.row(0).unwrap().matched, [7, 8]);
        assert_eq!(r.row(0).unwrap().target, Target::Step(Step::Theme));
        assert_eq!(results(&f.sources(Some("s1")), "> th", None), r);
    }

    #[test]
    fn a_query_starting_with_a_slash_lists_only_commands() {
        let f = fixture();
        let src = f.sources(Some("s1"));
        let r = results(&src, "/co", None);
        assert_eq!(
            r.outline(),
            [(Group::Commands, vec!["/context", "/compact"])]
        );
        assert_eq!(r.row(1).unwrap().target, Target::Command("/compact"));
        assert_eq!(r.row(1).unwrap().matched, [0, 1, 2]);
        // The slash alone lists the first five in order; `# note` is not a slash command.
        let all = results(&src, "/", None);
        assert_eq!(
            all.outline(),
            [(
                Group::Commands,
                vec!["/help", "/mode", "/plan", "/model", "/effort"]
            )]
        );
        assert_eq!(all.row(0).unwrap().matched, [0]);
    }

    #[test]
    fn the_users_own_commands_follow_the_built_in_ones() {
        let mut f = fixture();
        f.user_commands = vec![("/review", "Review the diff"), ("/compact", "Mine")];
        let src = f.sources(Some("s1"));
        let r = results(&src, "/rev", None);
        assert_eq!(r.outline(), [(Group::Commands, vec!["/review"])]);
        let row = r.row(0).unwrap();
        assert_eq!(row.target, Target::UserCommand("/review".into()));
        assert_eq!(row.subtitle.as_deref(), Some("Review the diff"));
        // A built-in name is not offered twice.
        let r = results(&src, "/compact", None);
        assert_eq!(r.row(0).unwrap().target, Target::Command("/compact"));
        assert!(r.rows().all(|row| row.subtitle.as_deref() != Some("Mine")));
    }

    #[test]
    fn nothing_matching_is_one_row_that_says_so() {
        let f = fixture();
        let src = f.sources(Some("s1"));
        let r = results(&src, "xyzzy", None);
        assert!(r.parts.is_empty());
        assert_eq!(r.nothing.as_deref(), Some("Nothing matches 'xyzzy'"));
        let r = results(&src, ">xyzzy", None);
        assert_eq!(r.nothing.as_deref(), Some("Nothing matches 'xyzzy'"));
        let r = results(&src, "/xyzzy", None);
        assert_eq!(r.nothing.as_deref(), Some("Nothing matches '/xyzzy'"));
    }

    #[test]
    fn actions_are_listed_only_when_they_can_run() {
        let f = fixture();
        let titles = |src: &Sources<'_>| -> Vec<String> {
            actions(src).into_iter().map(|r| r.title).collect()
        };
        // An approval waits on screen: its keys, Stop and Next session that needs you.
        let on = titles(&f.sources(Some("s1")));
        for t in ["Allow once", "Stop the turn", "Next session that needs you"] {
            assert!(on.contains(&t.to_string()), "{t}");
        }
        // An idle session: no approval and no turn to stop.
        let idle = titles(&f.sources(Some("s6")));
        assert!(!idle.contains(&"Allow once".to_string()));
        assert!(!idle.contains(&"Stop the turn".to_string()));
        assert!(idle.contains(&"Compact the conversation".to_string()));
        // No session on screen: nothing that acts on one.
        let none = f.sources(None);
        let r = results(&none, "", None);
        assert_eq!(r.parts[0].rows.len(), 5);
        assert_eq!(r.parts[0].rows[0].title, "Fix flaky parser test");
        assert_eq!(
            r.outline()[1],
            (
                Group::Suggested,
                vec![
                    "Fix flaky parser test",
                    "New session",
                    "Model manager",
                    "Settings"
                ]
            )
        );
        let none = titles(&none);
        assert!(!none.contains(&"Compact the conversation".to_string()));
        assert!(!none.contains(&"Go to the composer".to_string()));
        // A step without choices leaves its action out.
        let mut f = f;
        f.models.clear();
        assert!(!titles(&f.sources(Some("s1"))).contains(&"Change model".to_string()));
    }

    #[test]
    fn a_step_lists_its_choices_filtered_by_the_query() {
        let f = fixture();
        let src = f.sources(Some("s1"));
        let models = results(&src, "", Some(Step::Model));
        assert_eq!(
            models.outline(),
            [(
                Group::Choices(Step::Model),
                vec!["local/granite-4.2-8b", "anthropic/claude-opus-5-5"]
            )]
        );
        assert_eq!(Group::Choices(Step::Model).head(), "Model");
        let opus = results(&src, "opus", Some(Step::Model));
        assert_eq!(opus.len(), 1);
        assert_eq!(
            opus.row(0).unwrap().target,
            Target::Choice(Choice::Model("anthropic/claude-opus-5-5".into()))
        );
        let modes = results(&src, "", Some(Step::Mode));
        assert_eq!(
            modes.outline()[0].1,
            ["Plan", "Ask", "Accept edits", "Allow everything"],
            "auto only when allowed; Allow everything last, behind its dialog"
        );
        let sizes = results(&src, "", Some(Step::TextSize));
        assert_eq!(
            sizes.outline()[0].1,
            ["85 %", "92 %", "100 %", "110 %", "125 %", "150 %"]
        );
        assert_eq!(
            sizes.row(2).unwrap().target,
            Target::Choice(Choice::TextSize(100))
        );
        let efforts = results(&src, "", Some(Step::Effort));
        assert_eq!(
            efforts.row(0).unwrap().target,
            Target::Choice(Choice::Effort(None))
        );
        assert_eq!(efforts.len(), 7);
        // A model that says what it takes: Default and those.
        use ReasoningLevel::*;
        let control = low_types::ReasoningControl::levels([Off, Medium, XHigh]);
        let taken = Sources {
            efforts: Some(crate::app::EffortSet::of(&control)),
            ..f.sources(None)
        };
        let efforts = results(&taken, "", Some(Step::Effort));
        assert_eq!(
            efforts.outline()[0].1,
            ["Default", "Off", "Medium", "Extra high"]
        );
        // One whose effort cannot be set: Default alone.
        let fixed = Sources {
            efforts: Some(crate::app::EffortSet::of(
                &low_types::ReasoningControl::fixed(),
            )),
            ..f.sources(None)
        };
        assert_eq!(results(&fixed, "", Some(Step::Effort)).len(), 1);
        let none = results(&src, "zzz", Some(Step::Theme));
        assert_eq!(none.nothing.as_deref(), Some("Nothing matches 'zzz'"));
    }

    #[test]
    fn rows_move_with_wrapping_arrows_and_stopping_pages() {
        assert_eq!(moved(0, 5, -1, true), 4);
        assert_eq!(moved(4, 5, 1, true), 0);
        assert_eq!(moved(1, 5, 1, true), 2);
        assert_eq!(moved(1, 5, 9, false), 4);
        assert_eq!(moved(3, 5, -9, false), 0);
        assert_eq!(moved(7, 5, 0, false), 4);
        assert_eq!(moved(0, 0, 1, true), 0);
    }

    #[test]
    fn settings_are_indexed_by_label_and_section() {
        assert!(SETTINGS.iter().all(|s| !s.label.is_empty()));
        let in_context = SETTINGS
            .iter()
            .filter(|s| s.section == Section::Context)
            .count();
        assert_eq!(in_context, 9);
        let mut labels: Vec<_> = SETTINGS.iter().map(|s| (s.section, s.label)).collect();
        labels.dedup();
        assert_eq!(labels.len(), SETTINGS.len());
        // In the order of Settings' navigation.
        assert!(SETTINGS.windows(2).all(|w| w[0].section <= w[1].section));
        for s in Section::ALL {
            assert!(Tokens::get().icon(s.icon()).is_some(), "{}", s.icon());
        }
    }

    #[test]
    fn every_icon_is_one_of_the_set() {
        let f = fixture();
        let src = f.sources(Some("s1"));
        let mut all: Vec<Row> = actions(&src);
        all.extend(sessions(&src));
        all.extend(commands(&src));
        all.extend(projects(&src));
        all.extend(settings());
        for step in [
            Step::Model,
            Step::Effort,
            Step::Mode,
            Step::Theme,
            Step::TextSize,
            Step::Project,
        ] {
            all.extend(choices(&src, step));
        }
        for r in &all {
            assert!(
                Tokens::get().icon(r.icon).is_some(),
                "{}: {}",
                r.title,
                r.icon
            );
        }
        // Every action of the keyboard map is offered but the palette itself, the
        // switcher and "Session 1 to 9".
        let left_out = [Action::Palette, Action::Switcher, Action::GotoSession];
        for &a in Action::ALL {
            let listed = KEYED.iter().any(|k| k.0 == a);
            assert_eq!(listed, !left_out.contains(&a), "{}", a.name());
        }
    }
}
