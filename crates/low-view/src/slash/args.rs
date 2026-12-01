//! The command menu's second stage (ui-spec.md 5.17): once a command that takes an argument
//! is in the message (`/model `), the same menu lists that argument's choices, filtered by
//! what is typed after the space. Enter runs the command with the chosen one, Tab puts it
//! in, Esc closes the menu.
//!
//! [`arg_menu`] is pure: given what the view knows ([`ArgFacts`]), the rows of one command.
//! The terminal draws them; the apps can draw the same rows. A command whose argument is
//! free text (`/pin`) has a usage hint in place of a list; one whose list is still being
//! read (the models) says [`LOADING`] until it comes.

use crate::app::ModelsState;
use low_types::overview::Fit;
use low_types::{ModelRowSource, PermissionMode, Pin, ReasoningControl, ReasoningLevel};

/// The menu's foot while it lists a command's choices.
pub const ARG_KEYS: &str = "↑↓ move · Enter runs · Tab inserts · Esc closes";

/// A list that is still being read.
pub const LOADING: &str = "Loading…";

/// The mark of the value in effect now.
pub const CURRENT: &str = "current";

/// A local model that is not loaded: choosing it loads it with the next message.
pub const LOADS_ON_SEND: &str = "loads on send";

/// No model can be listed: nothing is signed in and no key is saved.
pub const SIGN_IN_TO_LIST: &str = "Sign in to list models";

/// Where [`SIGN_IN_TO_LIST`] sends the user.
pub const SIGN_IN_WHERE: &str = "/settings providers";

/// The one row when no choice holds what is typed; Enter then runs the line as typed.
pub const NO_CHOICE: &str = "Nothing listed matches · Enter runs it as typed";

/// Whether a command takes an argument, and whether it needs one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgNeed {
    /// It takes none: the menu closes once it is in.
    None,
    /// It runs alone too (`/theme`, `/usage`): Enter on its name runs it, Tab or a space
    /// lists its choices.
    Optional,
    /// It needs one (`/model`): Enter on its name lists the choices instead of running it.
    Required,
}

/// The built-in name an alias stands for: `/reasoning` is `/effort`, `/config` is
/// `/settings`, `/undo` is `/rewind`.
pub fn canonical(name: &str) -> &str {
    match name {
        "/reasoning" => "/effort",
        "/config" => "/settings",
        "/undo" => "/rewind",
        other => other,
    }
}

/// Whether the built-in command `name` (an alias too) takes an argument. A user's command
/// is [`ArgNeed::Optional`] when it has an argument hint (see [`ArgFacts::user`]).
pub fn arg_need(name: &str) -> ArgNeed {
    match canonical(name) {
        "/mode" | "/model" | "/effort" | "/pin" | "/unpin" | "/detach" => ArgNeed::Required,
        "/usage" | "/rewind" | "/memory" | "/settings" | "/models" | "/attach" | "/theme"
        | "/mouse" => ArgNeed::Optional,
        _ => ArgNeed::None,
    }
}

/// One choice of a command's argument.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    /// What goes after the command: `local/granite-4.2-3b`, `plan`, `docs/`.
    pub value: String,
    /// What the row says: the model's name, "Plan", the file's name.
    pub label: String,
    /// The short column after it: "reads images · $3 / $15", "Edits and commands ask first."
    pub detail: String,
    /// The value in effect now, marked [`CURRENT`].
    pub current: bool,
    /// The choice needs more typing after it (a folder, `--pages`): Enter puts it in, as
    /// Tab does, instead of running the command.
    pub more: bool,
}

/// A line of the list: a heading, a choice, or a disabled note ([`LOADING`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArgLine {
    Heading(String),
    Choice(Choice),
    Note { text: String, detail: String },
}

/// The menu's second stage for one command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArgMenu {
    /// The command, as the built-in name: `/model`.
    pub command: String,
    /// The title row: "/model · choose a model".
    pub title: String,
    /// The list, in order; empty with a hint.
    pub lines: Vec<ArgLine>,
    /// A free-text argument's usage, shown in place of a list: "/pin <text> · keep a note
    /// in mind for the rest of the session". Enter runs the line as typed.
    pub hint: Option<String>,
}

impl ArgMenu {
    /// The choices, in order (headings and notes left out).
    pub fn choices(&self) -> Vec<&Choice> {
        self.lines
            .iter()
            .filter_map(|l| match l {
                ArgLine::Choice(c) => Some(c),
                _ => None,
            })
            .collect()
    }

    /// The choice in effect now, by its place among [`ArgMenu::choices`].
    pub fn current(&self) -> Option<usize> {
        self.choices().iter().position(|c| c.current)
    }
}

/// A ChatGPT plan account whose models are not listed (yet).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanList {
    /// The group's heading: "ChatGPT plan · ada@example.com".
    pub heading: String,
    /// Its list is being read: [`LOADING`] under the heading. Otherwise nothing shows.
    pub loading: bool,
}

/// What the view knows that the choices come from. Each list is the view's own; an empty
/// one lists nothing.
#[derive(Clone, Debug, Default)]
pub struct ArgFacts<'a> {
    /// The session's model, `provider/model`.
    pub model: &'a str,
    /// The models to choose (`models.list`, `ModelsState::rows`) and what is known of the
    /// local ones; `None`: this view cannot list them (it shows the current one and how to
    /// type another). Rows not read yet show [`LOADING`].
    pub models: Option<&'a ModelsState>,
    /// The models used most recently, newest first: listed first, under "Recent".
    pub recents: &'a [String],
    /// Signed-in plan accounts that have no models listed yet.
    pub plans: &'a [PlanList],
    pub mode: PermissionMode,
    /// The session offers Auto.
    pub auto_allowed: bool,
    pub reasoning: Option<ReasoningLevel>,
    /// The levels the model accepts; `None`: not said (every level is offered).
    pub reasoning_control: Option<&'a ReasoningControl>,
    /// The themes there are, by name, and the one in effect.
    pub themes: &'a [String],
    pub theme: &'a str,
    /// The wheel is the view's (`/mouse`); `None`: the view has no such switch.
    pub mouse: Option<bool>,
    /// The files attached to the next message: name and what is known of it.
    pub tray: &'a [(String, String)],
    /// `/attach`'s entries for the word being typed (the folder's files and folders whose
    /// names start with it), made by the view, which reads the disk; `None`: it cannot.
    pub paths: Option<&'a [Choice]>,
    /// The pinned notes.
    pub pins: &'a [Pin],
    /// The user's messages, newest first, for `/rewind`.
    pub turns: &'a [String],
    /// The user's own commands: name (with its slash), argument hint, description.
    pub user: &'a [(String, String, String)],
}

/// What Enter on the value in effect says; nothing is sent.
pub fn already(command: &str, label: &str) -> String {
    match command {
        "/model" => format!("{label} is this session's model already"),
        "/mode" => format!("the mode is {label} already"),
        "/effort" => format!("the effort is {label} already"),
        "/theme" => format!("the theme is {label} already"),
        "/mouse" => format!("the mouse is {label} already"),
        _ => format!("{label} is in use already"),
    }
}

/// The menu's foot while it shows a free-text argument's usage.
pub const HINT_KEYS: &str = "type the argument · Enter runs · Esc closes";

/// The title of a command's choices: "/model · choose a model".
pub fn title(command: &str) -> String {
    let what = match command {
        "/model" => "choose a model",
        "/mode" => "choose a permission mode",
        "/effort" => "choose the reasoning effort",
        "/theme" => "choose a theme",
        "/usage" => "choose a range",
        "/mouse" => "who has the wheel",
        "/attach" => "choose a file to attach",
        "/detach" => "take back a file",
        "/settings" => "choose a page",
        "/models" => "choose a view",
        "/memory" => "the memory files",
        "/unpin" => "drop a pinned note",
        "/rewind" => "how many turns back",
        "/pin" => "type the note",
        _ => "type its argument",
    };
    format!("{command} · {what}")
}

/// The choices that hold `filter`, ignoring case: those whose value or label starts with
/// it, then those that hold it, then those that hold its letters in order; each in the
/// order given.
pub fn filter_choices(filter: &str, choices: Vec<Choice>) -> Vec<Choice> {
    let q = filter.trim().to_lowercase();
    if q.is_empty() {
        return choices;
    }
    let mut tiers: [Vec<Choice>; 3] = Default::default();
    for c in choices {
        let (v, l) = (c.value.to_lowercase(), c.label.to_lowercase());
        let tier = if v.starts_with(&q) || l.starts_with(&q) {
            0
        } else if v.contains(&q) || l.contains(&q) {
            1
        } else if super::subsequence(&q, &v) || super::subsequence(&q, &l) {
            2
        } else {
            continue;
        };
        tiers[tier].push(c);
    }
    tiers.into_iter().flatten().collect()
}

fn choice(value: impl Into<String>, label: impl Into<String>, detail: impl Into<String>) -> Choice {
    Choice {
        value: value.into(),
        label: label.into(),
        detail: detail.into(),
        ..Choice::default()
    }
}

fn note(text: impl Into<String>) -> ArgLine {
    ArgLine::Note {
        text: text.into(),
        detail: String::new(),
    }
}

fn listed(filter: &str, choices: Vec<Choice>, empty: &str) -> Vec<ArgLine> {
    if choices.is_empty() {
        return vec![note(empty)];
    }
    filter_choices(filter, choices)
        .into_iter()
        .map(ArgLine::Choice)
        .collect()
}

/// The second stage for the command `name` (with its slash, an alias too) with `filter`
/// typed after it; `None` when the command takes no argument or is not known.
pub fn arg_menu(name: &str, filter: &str, f: &ArgFacts<'_>) -> Option<ArgMenu> {
    let command = canonical(name).to_string();
    let menu = |lines: Vec<ArgLine>| ArgMenu {
        command: command.clone(),
        title: title(&command),
        lines,
        hint: None,
    };
    let hint = |hint: String| ArgMenu {
        command: command.clone(),
        title: title(&command),
        lines: Vec::new(),
        hint: Some(hint),
    };
    Some(match command.as_str() {
        "/model" => menu(model_lines(filter, f)),
        "/mode" => menu(listed(filter, mode_choices(f), "")),
        "/effort" => match f.reasoning_control {
            Some(c) if !c.adjustable => menu(vec![note("This model's effort cannot be set")]),
            _ => menu(listed(filter, effort_choices(f), "")),
        },
        "/theme" => menu(listed(filter, theme_choices(f), "No themes")),
        "/usage" => menu(listed(filter, usage_choices(), "")),
        "/mouse" => menu(listed(filter, mouse_choices(f.mouse?), "")),
        "/memory" => menu(listed(
            filter,
            vec![choice("reload", "reload", "re-read LOW.md / AGENTS.md")],
            "",
        )),
        "/settings" => menu(listed(filter, settings_choices(), "")),
        "/models" => menu(listed(filter, models_view_choices(), "")),
        "/pin" => hint(format!(
            "/pin <text> · {}",
            "keep a note in mind for the rest of the session"
        )),
        "/unpin" => menu(listed(
            filter,
            f.pins
                .iter()
                .map(|p| choice(p.id.to_string(), p.text.clone(), format!("note {}", p.id)))
                .collect(),
            "No notes are pinned",
        )),
        "/rewind" => menu(listed(filter, rewind_choices(f), "Nothing to rewind")),
        "/detach" => menu(listed(filter, detach_choices(f), "No files are attached")),
        "/attach" => attach_menu(filter, f, menu, hint)?,
        _ => {
            let (_, args, about) = f.user.iter().find(|(n, _, _)| *n == command)?;
            if args.trim().is_empty() {
                return None;
            }
            let about = if about.is_empty() {
                String::new()
            } else {
                format!(" · {about}")
            };
            hint(format!("{command} {args}{about}"))
        }
    })
}

/// `/attach`: the files and folders for the word typed, or its flags after `--`.
fn attach_menu(
    filter: &str,
    f: &ArgFacts<'_>,
    menu: impl Fn(Vec<ArgLine>) -> ArgMenu,
    hint: impl Fn(String) -> ArgMenu,
) -> Option<ArgMenu> {
    if filter.starts_with("--") {
        let flags = vec![
            choice("--text", "--text", "send it as text"),
            choice("--original", "--original", "send the file as it is"),
            Choice {
                more: true,
                ..choice("--pages ", "--pages a-b", "only these pages")
            },
            Choice {
                more: true,
                ..choice("--lines ", "--lines a-b", "only these lines")
            },
            Choice {
                more: true,
                ..choice("--tail ", "--tail n", "the last n lines")
            },
        ];
        let q = filter.trim_start_matches('-');
        let shown = filter_choices(q, flags);
        return Some(menu(shown.into_iter().map(ArgLine::Choice).collect()));
    }
    Some(match f.paths {
        None => hint("/attach <path>… [--text|--original|--pages a-b|--lines a-b|--tail n]".into()),
        Some([]) => menu(vec![note("No file there has that name")]),
        Some(paths) => menu(paths.iter().cloned().map(ArgLine::Choice).collect()),
    })
}

fn mode_choices(f: &ArgFacts<'_>) -> Vec<Choice> {
    let offered = PermissionMode::offered(f.auto_allowed);
    crate::palette::MODES
        .iter()
        .filter(|(m, _, _)| offered.contains(m))
        .map(|(m, label, about)| Choice {
            current: *m == f.mode,
            ..choice(m.as_str(), *label, *about)
        })
        .collect()
}

fn effort_choices(f: &ArgFacts<'_>) -> Vec<Choice> {
    let accepted = |l: ReasoningLevel| {
        f.reasoning_control
            .is_none_or(|c| c.levels.is_empty() || c.levels.contains(&l))
    };
    crate::palette::EFFORTS
        .iter()
        .filter(|(l, _)| l.is_none_or(accepted))
        .map(|(l, label)| {
            let (value, about) = match l {
                None => ("default", "the model's own"),
                Some(ReasoningLevel::Off) => ("off", "no reasoning"),
                Some(l) => (l.as_str(), ""),
            };
            Choice {
                current: *l == f.reasoning,
                ..choice(value, *label, about)
            }
        })
        .collect()
}

fn theme_choices(f: &ArgFacts<'_>) -> Vec<Choice> {
    f.themes
        .iter()
        .map(|name| {
            let about = match crate::theme::builtin(name) {
                Some(t) if t.terminal_default => "the terminal's own colours",
                Some(t) if t.high_contrast => "high contrast",
                Some(t) if t.dark => "dark",
                Some(_) => "light",
                None => "your theme",
            };
            Choice {
                current: name == f.theme,
                ..choice(name.clone(), name.clone(), about)
            }
        })
        .collect()
}

fn usage_choices() -> Vec<Choice> {
    vec![
        choice("day", "day", "today"),
        choice("week", "week", "the last 7 days (the default)"),
        choice("month", "month", "the last 30 days"),
        choice("all", "all", "everything recorded"),
        choice("session", "session", "this session's requests"),
    ]
}

fn mouse_choices(on: bool) -> Vec<Choice> {
    vec![
        Choice {
            current: on,
            ..choice("on", "on", "the wheel scrolls the chat")
        },
        Choice {
            current: !on,
            ..choice("off", "off", "the terminal selects text")
        },
    ]
}

fn settings_choices() -> Vec<Choice> {
    crate::app::terminal::NAV
        .iter()
        .map(|p| {
            let about = if p.is_screen() { "full screen" } else { "" };
            choice(p.slug(), p.title(), about)
        })
        .collect()
}

fn models_view_choices() -> Vec<Choice> {
    vec![
        choice("library", "Library", "the models you have"),
        choice("discover", "Discover", "models to download"),
        choice("activity", "Activity", "downloads, loads and benches"),
    ]
}

fn rewind_choices(f: &ArgFacts<'_>) -> Vec<Choice> {
    f.turns
        .iter()
        .enumerate()
        .map(|(i, text)| {
            let n = i + 1;
            let first = text.lines().next().unwrap_or("").trim();
            let back = if n == 1 {
                "1 turn back".to_string()
            } else {
                format!("{n} turns back")
            };
            choice(n.to_string(), first, back)
        })
        .collect()
}

fn detach_choices(f: &ArgFacts<'_>) -> Vec<Choice> {
    let mut out: Vec<Choice> = f
        .tray
        .iter()
        .enumerate()
        .map(|(i, (name, facts))| choice((i + 1).to_string(), name.clone(), facts.clone()))
        .collect();
    if !out.is_empty() {
        out.push(choice("all", "all", "take back every file"));
    }
    out
}

/// What a model's row says after its name: its hint (price, "reads images", speed), and
/// for a local model whether it fits, its size, and whether it is loaded.
pub fn model_detail(models: &ModelsState, row: &low_types::ModelRow) -> String {
    let mut parts: Vec<String> = Vec::new();
    let local = row.source == ModelRowSource::Local;
    if let Some(h) = &row.hint {
        for p in h.split(" · ") {
            // Under "Local models" the word says nothing.
            if !(local && p == "Local") && !p.is_empty() {
                parts.push(p.to_string());
            }
        }
    }
    if local {
        if row.fit == Some(Fit::Fits) {
            parts.push("Fits".into());
        }
        let bytes = models.overview.as_ref().and_then(|o| {
            o.installed
                .iter()
                .find(|m| m.model == row.id)
                .map(|m| m.bytes)
        });
        if let Some(b) = bytes.filter(|b| *b > 0) {
            parts.push(crate::format::bytes(b));
        }
        let state = match models.row_note(row) {
            Some("Stopped") => LOADS_ON_SEND,
            Some("Tight") => "Tight · loads on send",
            Some(other) => other,
            None => "",
        };
        if !state.is_empty() {
            parts.push(state.into());
        }
    }
    parts.join(" · ")
}

fn model_lines(filter: &str, f: &ArgFacts<'_>) -> Vec<ArgLine> {
    let q = filter.trim().to_lowercase();
    let holds = |s: &str| q.is_empty() || s.to_lowercase().contains(&q);
    let current_line = |lines: &mut Vec<ArgLine>| {
        if !f.model.is_empty() && holds(f.model) {
            lines.push(ArgLine::Heading("Current".into()));
            lines.push(ArgLine::Choice(Choice {
                current: true,
                ..choice(f.model, f.model, "")
            }));
        }
    };
    let mut lines = Vec::new();
    let Some(models) = f.models else {
        current_line(&mut lines);
        lines.push(note("Type another as provider/model"));
        return lines;
    };
    if !models.rows_read {
        current_line(&mut lines);
        lines.push(note(LOADING));
        return lines;
    }
    let groups = models.picker(f.recents, filter);
    // The model in use is always there to see, listed or not.
    if !models.rows.iter().any(|r| r.id == f.model) {
        current_line(&mut lines);
    }
    for (heading, rows) in &groups {
        lines.push(ArgLine::Heading(heading.clone()));
        for p in rows {
            lines.push(ArgLine::Choice(Choice {
                current: p.row.id == f.model,
                ..choice(
                    p.row.id.clone(),
                    p.row.name.clone(),
                    model_detail(models, p.row),
                )
            }));
        }
    }
    for plan in f.plans.iter().filter(|p| p.loading) {
        lines.push(ArgLine::Heading(plan.heading.clone()));
        lines.push(note(LOADING));
    }
    if models.rows.is_empty() && f.plans.is_empty() {
        lines.push(ArgLine::Note {
            text: SIGN_IN_TO_LIST.into(),
            detail: SIGN_IN_WHERE.into(),
        });
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{LocalState, ModelRow};

    fn row(id: &str, name: &str, group: &str, source: ModelRowSource) -> ModelRow {
        ModelRow {
            id: id.into(),
            name: name.into(),
            provider: id.split('/').next().unwrap().into(),
            group: group.into(),
            source,
            state: None,
            fit: None,
            read_tps: None,
            hint: None,
        }
    }

    fn texts(m: &ArgMenu) -> Vec<String> {
        m.lines
            .iter()
            .map(|l| match l {
                ArgLine::Heading(h) => format!("# {h}"),
                ArgLine::Choice(c) => {
                    let mark = if c.current { " *" } else { "" };
                    format!("{}{mark}", c.value)
                }
                ArgLine::Note { text, .. } => format!("({text})"),
            })
            .collect()
    }

    fn models() -> ModelsState {
        let mut granite = row(
            "local/granite-4.2-3b",
            "granite-4.2-3b",
            "Local models",
            ModelRowSource::Local,
        );
        granite.state = Some(LocalState::Stopped);
        granite.fit = Some(Fit::Fits);
        granite.hint = Some("Local · reads images".into());
        let mut opus = row(
            "anthropic/claude-opus-5-5",
            "Claude Opus 5.5",
            "Anthropic",
            ModelRowSource::ApiKey,
        );
        opus.hint = Some("$5 / $25 · reads images".into());
        let mut sol = row(
            "chatgpt/gpt-6.2-sol",
            "gpt-6.2-sol",
            "ChatGPT plan · ada@example.com",
            ModelRowSource::ChatgptPlan,
        );
        sol.hint = Some("Plan".into());
        let mut ms = ModelsState::default();
        ms.rows = vec![granite, opus, sol];
        ms.rows_read = true;
        ms
    }

    #[test]
    fn the_models_are_grouped_with_the_recent_ones_first() {
        let ms = models();
        let recents = vec!["chatgpt/gpt-6.2-sol".to_string()];
        let f = ArgFacts {
            model: "anthropic/claude-opus-5-5",
            models: Some(&ms),
            recents: &recents,
            ..ArgFacts::default()
        };
        let m = arg_menu("/model", "", &f).unwrap();
        assert_eq!(m.title, "/model · choose a model");
        assert_eq!(
            texts(&m),
            [
                "# Recent",
                "chatgpt/gpt-6.2-sol",
                "# Local models",
                "local/granite-4.2-3b",
                "# Anthropic",
                "anthropic/claude-opus-5-5 *",
            ]
        );
        let granite = m.choices()[1].clone();
        assert_eq!(granite.detail, "reads images · Fits · loads on send");
        assert_eq!(m.current(), Some(2));
        // Filtering narrows; the recent group gives way to the groups.
        let m = arg_menu("/model", "gpt", &f).unwrap();
        assert_eq!(
            texts(&m),
            ["# ChatGPT plan · ada@example.com", "chatgpt/gpt-6.2-sol"]
        );
    }

    #[test]
    fn the_models_say_loading_until_they_are_read() {
        let ms = ModelsState::default();
        let plans = vec![PlanList {
            heading: "ChatGPT plan · ada@example.com".into(),
            loading: true,
        }];
        let f = ArgFacts {
            model: "local/granite-4.2-3b",
            models: Some(&ms),
            plans: &plans,
            ..ArgFacts::default()
        };
        let m = arg_menu("/model", "", &f).unwrap();
        assert_eq!(
            texts(&m),
            ["# Current", "local/granite-4.2-3b *", "(Loading…)"]
        );
        let mut read = ModelsState::default();
        read.rows_read = true;
        let m = arg_menu(
            "/model",
            "",
            &ArgFacts {
                models: Some(&read),
                ..f.clone()
            },
        )
        .unwrap();
        assert!(texts(&m).ends_with(&[
            "# ChatGPT plan · ada@example.com".to_string(),
            "(Loading…)".to_string()
        ]));
        // Nothing to list and no account: how to get some.
        read.rows.clear();
        let m = arg_menu(
            "/model",
            "",
            &ArgFacts {
                models: Some(&read),
                plans: &[],
                ..f
            },
        )
        .unwrap();
        assert!(texts(&m).contains(&format!("({SIGN_IN_TO_LIST})")));
    }

    #[test]
    fn modes_efforts_and_free_text() {
        let f = ArgFacts {
            mode: PermissionMode::Ask,
            ..ArgFacts::default()
        };
        let m = arg_menu("/mode", "", &f).unwrap();
        assert_eq!(
            texts(&m),
            ["plan", "ask *", "accept-edits", "allow-all"],
            "Auto only when offered"
        );
        assert_eq!(m.choices()[3].label, "Allow everything");
        let control = ReasoningControl::levels([ReasoningLevel::Low, ReasoningLevel::High]);
        let f = ArgFacts {
            reasoning_control: Some(&control),
            reasoning: Some(ReasoningLevel::High),
            ..ArgFacts::default()
        };
        let m = arg_menu("/reasoning", "", &f).unwrap();
        assert_eq!(m.command, "/effort");
        assert_eq!(texts(&m), ["default", "low", "high *"]);
        let m = arg_menu("/pin", "x", &f).unwrap();
        assert!(m.lines.is_empty() && m.hint.unwrap().starts_with("/pin <text>"));
        assert_eq!(arg_menu("/help", "", &f), None);
        assert_eq!(arg_need("/model"), ArgNeed::Required);
        assert_eq!(arg_need("/theme"), ArgNeed::Optional);
        assert_eq!(arg_need("/compact"), ArgNeed::None);
    }
}
