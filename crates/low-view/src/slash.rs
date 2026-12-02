//! Slash commands, `# note` and `!command` typed in the composer.

use low_types::{Command, ModelRef, Op, PermissionMode, ReasoningLevel};

pub mod args;
pub use args::{
    ARG_KEYS, ArgFacts, ArgLine, ArgMenu, ArgNeed, Choice, PlanList, arg_menu, arg_need,
};

#[derive(Clone, Debug, PartialEq)]
pub enum UiCommand {
    Op(Op),
    Help,
    Quit,
    Theme(Option<String>),
    ToggleThinking,
    SwitchUi,
    /// Undo the last `n` turns (conversation and files).
    Rewind(usize),
    /// Feedback to show the user (e.g. unknown command).
    Note(String),
    /// `/usage [day|week|month|all|session]`: the apps open the Usage screen on it; the
    /// terminal asks the engine for the text report (`Command::Usage`).
    Usage(String),
    /// `/skills`: list the skills this session offers (the apps open Settings › Skills).
    Skills,
    /// `/fork`: fork this session from its last message and open the fork.
    Fork,
    /// `/attach <path>… [--text|--original|--pages a-b|--lines a-b|--tail n]`: attach
    /// files to the next message (plan-attachments 7.13), the arguments as typed; empty:
    /// list the tray.
    Attach(String),
    /// `/detach <n>` takes file `n` of the tray back; `/detach all` (`None`) takes them all.
    Detach(Option<u32>),
    /// `/files`: the files in context and their tokens.
    Files,
    /// `/settings [words]` (and `/config`): the terminal's settings area, on the section
    /// the words name or searching for them; the apps open their own Settings.
    Settings(String),
    /// `/models [discover|activity]`: the model manager, on that view.
    Models(String),
    /// `/agents`: the session's sub-agents (the apps' Agents tab, the terminal's Agents
    /// screen).
    Agents,
}

/// `(command, arguments, description)` for help and completion.
pub const COMMANDS: &[(&str, &str, &str)] = &[
    ("/help", "", "keys and commands"),
    (
        "/mode",
        "plan|ask|accept-edits|auto|allow-all",
        "permission mode (Shift+Tab cycles)",
    ),
    ("/plan", "", "read-only planning mode"),
    ("/model", "<provider/model>", "switch this session's model"),
    (
        "/effort",
        "off|low|medium|high|xhigh|max|default",
        "reasoning effort",
    ),
    (
        "/context",
        "",
        "what is in the context window and what it costs",
    ),
    ("/compact", "", "summarise the conversation to free context"),
    ("/clear", "", "start fresh (keeps the session)"),
    ("/stats", "", "tokens, speeds and time for this session"),
    ("/agents", "", "the sub-agents and what each is doing"),
    (
        "/usage",
        "day|week|month|all|session",
        "tokens and cost over time",
    ),
    (
        "/pin",
        "<text>",
        "keep a note in mind for the rest of the session",
    ),
    ("/unpin", "<n>", "drop pinned note n"),
    (
        "/rewind",
        "[n]",
        "go back n turns, restoring files the agent changed",
    ),
    ("/memory", "reload", "re-read LOW.md / AGENTS.md"),
    ("/skills", "", "the skills this session offers"),
    (
        "/settings",
        "[section or words]",
        "settings, models and usage",
    ),
    ("/models", "[discover|activity]", "the model manager"),
    (
        "/attach",
        "<path>… [--text|--original|--pages a-b|--lines a-b|--tail n]",
        "attach files to the next message",
    ),
    ("/detach", "<n>|all", "take back an attached file"),
    ("/files", "", "the files in context and their tokens"),
    (
        "/fork",
        "",
        "copy this session into a new one and continue there",
    ),
    ("# <note>", "", "remember a line in this project's LOW.md"),
    (
        "/theme",
        "[name]",
        "switch theme (low-dark, low-light, high-contrast, mono, …)",
    ),
    (
        "/thinking",
        "",
        "show or hide the model's reasoning (Ctrl+T)",
    ),
    (
        "/mouse",
        "on|off",
        "the wheel scrolls the chat, or the terminal selects",
    ),
    ("/app", "", "switch to the app (/tui switches back)"),
    ("/quit", "", "exit (Ctrl+D)"),
];

/// Every name `parse` reads as a built-in command, aliases included. A user command
/// (`<config>/commands/*.md`) of one of these names is never run: built-in names win.
pub const BUILTIN: &[&str] = &[
    "/help",
    "/?",
    "/quit",
    "/exit",
    "/q",
    "/plan",
    "/ask",
    "/edits",
    "/auto",
    "/mode",
    "/model",
    "/effort",
    "/reasoning",
    "/context",
    "/ctx",
    "/compact",
    "/clear",
    "/new",
    "/stats",
    "/agents",
    "/usage",
    "/pin",
    "/unpin",
    "/memory",
    "/skills",
    "/settings",
    "/config",
    "/models",
    "/fork",
    "/attach",
    "/detach",
    "/files",
    "/theme",
    "/thinking",
    "/mouse",
    "/rewind",
    "/undo",
    "/app",
    "/gui",
    "/tui",
];

/// The command a line starts with (`/review` of `/review src/lib.rs`), if it starts with
/// one: not `//`, `# note` or `!command`.
pub fn command_name(line: &str) -> Option<&str> {
    let line = line.trim();
    if !line.starts_with('/') || line.starts_with("//") {
        return None;
    }
    line.split(char::is_whitespace).next()
}

/// The line names a built-in command (or an alias of one), which wins over a user command
/// of the same name.
pub fn is_builtin(line: &str) -> bool {
    command_name(line).is_some_and(|name| BUILTIN.contains(&name))
}

/// `/app`, which hands the session to the app; `/gui` and `/tui` only switch views.
pub fn is_hand_off(line: &str) -> bool {
    command_name(line) == Some("/app")
}

/// Commands whose name starts with `prefix` (for completion hints).
pub fn completions(prefix: &str) -> Vec<&'static (&'static str, &'static str, &'static str)> {
    COMMANDS
        .iter()
        .filter(|(c, _, _)| c.starts_with(prefix))
        .collect()
}

// ---------------------------------------------------------------------------------------
// The command menu (ui-spec.md 5.17): `/` at the start of the message opens it in the
// terminal and in both apps, with these words and keys. `tests/fixtures/ui/slash.json`
// holds the vectors the Mac app passes too.

/// The menu's one disabled row when no command matches what is typed.
pub const NO_MATCH: &str = "No commands match";

/// The menu's foot: its keys.
pub const MENU_KEYS: &str = "↑↓ move · Enter or Tab inserts · Esc closes";

/// The menu's accessible name.
pub const MENU_NAME: &str = "Commands";

/// What the composer knows of the command its text starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Validity {
    /// A built-in command (or an alias of one) or one of the user's: drawn in the accent.
    Known,
    /// Still being typed: the menu lists the commands it may become.
    Partial,
    /// No command has this name: drawn in the warning colour, with [`unknown_hint`]; Enter
    /// keeps the text and says [`unknown_note`].
    Unknown,
}

/// Whether `name` (with its slash) names a command: a built-in one, an alias of one, or one
/// of `user`'s (the user's own command names, with their slash).
pub fn is_known(name: &str, user: &[&str]) -> bool {
    BUILTIN.contains(&name) || user.contains(&name)
}

/// The command names the menu offers, in its order: the built-in ones as `COMMANDS` lists
/// them (`# <note>` is not one), then the user's that no built-in one has the name of.
pub fn menu_names<'a>(user: &'a [&'a str]) -> impl Iterator<Item = &'a str> + 'a {
    COMMANDS
        .iter()
        .map(|c| c.0)
        .filter(|n| n.starts_with('/'))
        .chain(
            user.iter()
                .copied()
                .filter(|n| n.starts_with('/') && !BUILTIN.contains(n)),
        )
}

fn subsequence(needle: &str, hay: &str) -> bool {
    let mut hay = hay.chars();
    needle.chars().all(|c| hay.any(|h| h == c))
}

/// The items whose name (`name(item)`, with its slash) matches `query` (what is typed after
/// the `/`), ignoring case: those that start with it, then those that hold its letters in
/// order, each in the order given.
pub fn rank<'a, T>(query: &str, items: &'a [T], name: impl Fn(&T) -> &str) -> Vec<&'a T> {
    let q = query.to_lowercase();
    let (mut prefix, mut other) = (Vec::new(), Vec::new());
    for item in items {
        let n = name(item);
        let n = n.strip_prefix('/').unwrap_or(n).to_lowercase();
        if n.starts_with(&q) {
            prefix.push(item);
        } else if subsequence(&q, &n) {
            other.push(item);
        }
    }
    prefix.extend(other);
    prefix
}

/// What is known of the command `line` starts with; `None` when it starts with none (plain
/// text, `//`, `# note`, `!command`). `user` is the user's own command names.
///
/// A name the line goes on after (a space, arguments) is [`Validity::Known`] or
/// [`Validity::Unknown`]; one still being typed is `Partial` while a command's name starts
/// with it or holds its letters in order.
pub fn validity(line: &str, user: &[&str]) -> Option<Validity> {
    let name = command_name(line)?;
    if is_known(name, user) {
        return Some(Validity::Known);
    }
    let typing = line.trim_start().len() == name.len();
    let q = &name[1..];
    let names: Vec<&str> = menu_names(user).collect();
    if typing && !rank(q, &names, |n| n).is_empty() {
        return Some(Validity::Partial);
    }
    Some(Validity::Unknown)
}

/// The quiet hint under the message while its command is unknown.
pub fn unknown_hint(name: &str) -> String {
    format!("No command {name} · Tab to see them")
}

/// What Enter on an unknown command says; the text stays in the box.
pub fn unknown_note(name: &str) -> String {
    format!("No command {name} · Tab to see them, or start with // to send it as text")
}

/// Enter in the menu runs the command when its name is typed in full (a command that needs
/// arguments says how to give them); otherwise it puts the chosen command in, and the
/// arguments are typed next. Tab always puts it in.
pub fn runs_on_enter(typed: &str, name: &str) -> bool {
    typed == name
}

/// Parse a composer line. `None` when it is not a slash command, `# note` or `!command`.
pub fn parse(input: &str) -> Option<UiCommand> {
    let line = input.trim();
    // `# note` appends to the project's LOW.md.
    if let Some(note) = line.strip_prefix("# ")
        && !note.contains('\n')
        && !note.trim().is_empty()
    {
        return Some(UiCommand::Op(Op::Command {
            command: Command::Remember {
                text: note.trim().to_string(),
            },
        }));
    }
    // `!command` runs a shell command and sends its output with the next message;
    // `!!command` runs it for the user alone.
    if let Some(rest) = line.strip_prefix('!') {
        let (command, add_to_context) = match rest.strip_prefix('!') {
            Some(c) => (c.trim(), false),
            None => (rest.trim(), true),
        };
        return Some(if command.is_empty() {
            UiCommand::Note(
                "usage: !<command> runs it and shows the model its output; !!<command> runs it just for you"
                    .into(),
            )
        } else {
            UiCommand::Op(Op::Command {
                command: Command::RunShell {
                    command: command.to_string(),
                    add_to_context,
                },
            })
        });
    }
    if !line.starts_with('/') || line.starts_with("//") {
        return None;
    }
    let (cmd, arg) = match line.split_once(char::is_whitespace) {
        Some((c, a)) => (c, a.trim()),
        None => (line, ""),
    };
    let op = |o: Op| Some(UiCommand::Op(o));
    match cmd {
        "/help" | "/?" => Some(UiCommand::Help),
        "/quit" | "/exit" | "/q" => Some(UiCommand::Quit),
        "/plan" => op(Op::SetMode {
            mode: PermissionMode::Plan,
        }),
        "/ask" => op(Op::SetMode {
            mode: PermissionMode::Ask,
        }),
        "/edits" => op(Op::SetMode {
            mode: PermissionMode::AcceptEdits,
        }),
        "/auto" => op(Op::SetMode {
            mode: PermissionMode::Auto,
        }),
        "/mode" => match arg.parse::<PermissionMode>() {
            Ok(mode) => op(Op::SetMode { mode }),
            Err(_) => Some(UiCommand::Note(
                "usage: /mode plan|ask|accept-edits|auto|allow-all".into(),
            )),
        },
        // Move this session to another model in place (`Op::SetModel`): what the model
        // pickers and the toast's "Use in this session" send.
        "/model" => match arg.parse::<ModelRef>() {
            Ok(model) => op(Op::SetModel { model }),
            Err(_) => Some(UiCommand::Note("usage: /model <provider/model>".into())),
        },
        "/effort" | "/reasoning" => {
            if arg.is_empty() || arg == "default" {
                op(Op::SetReasoning { level: None })
            } else {
                match arg.parse::<ReasoningLevel>() {
                    Ok(l) => op(Op::SetReasoning { level: Some(l) }),
                    Err(e) => Some(UiCommand::Note(e)),
                }
            }
        }
        "/context" | "/ctx" => op(Op::Command {
            command: Command::ContextReport,
        }),
        "/compact" => op(Op::Command {
            command: Command::Compact,
        }),
        "/clear" | "/new" => op(Op::Command {
            command: Command::Clear,
        }),
        "/stats" => op(Op::Command {
            command: Command::Stats,
        }),
        "/skills" => Some(UiCommand::Skills),
        "/settings" | "/config" => Some(UiCommand::Settings(arg.to_string())),
        "/models" => Some(UiCommand::Models(arg.to_string())),
        "/attach" => Some(UiCommand::Attach(arg.to_string())),
        "/detach" => match arg {
            "all" => Some(UiCommand::Detach(None)),
            n => match n.parse::<u32>() {
                Ok(n) if n >= 1 => Some(UiCommand::Detach(Some(n))),
                _ => Some(UiCommand::Note("usage: /detach <number>|all".into())),
            },
        },
        "/files" => Some(UiCommand::Files),
        "/agents" => Some(UiCommand::Agents),
        "/fork" => Some(UiCommand::Fork),
        "/usage" => match arg {
            "" => Some(UiCommand::Usage("week".into())),
            "day" | "today" => Some(UiCommand::Usage("day".into())),
            "week" | "month" | "all" | "session" => Some(UiCommand::Usage(arg.into())),
            _ => Some(UiCommand::Note(
                "usage: /usage day|week|month|all|session".into(),
            )),
        },
        "/pin" => {
            if arg.is_empty() {
                Some(UiCommand::Note("usage: /pin <text to keep in mind>".into()))
            } else {
                op(Op::Command {
                    command: Command::Pin {
                        text: arg.to_string(),
                    },
                })
            }
        }
        "/unpin" => match arg.parse::<u32>() {
            Ok(id) => op(Op::Command {
                command: Command::Unpin { id },
            }),
            Err(_) => Some(UiCommand::Note(
                "usage: /unpin <number> (numbers are listed in /context)".into(),
            )),
        },
        "/memory" => match arg {
            "reload" | "" => op(Op::Command {
                command: Command::MemoryReload,
            }),
            _ => Some(UiCommand::Note("usage: /memory reload".into())),
        },
        "/theme" => Some(UiCommand::Theme((!arg.is_empty()).then(|| arg.to_string()))),
        "/thinking" => Some(UiCommand::ToggleThinking),
        "/rewind" | "/undo" => match if arg.is_empty() {
            Ok(1)
        } else {
            arg.parse::<usize>()
        } {
            Ok(n) if n >= 1 => Some(UiCommand::Rewind(n)),
            _ => Some(UiCommand::Note("usage: /rewind [number of turns]".into())),
        },
        // `/app` from the terminal interface hands the session to the app; `/gui` is its
        // old name.
        "/app" | "/gui" | "/tui" => Some(UiCommand::SwitchUi),
        // The terminal interface reads `/mouse` itself (`low-tui`); the apps always
        // scroll with the wheel.
        "/mouse" => Some(UiCommand::Note(
            "/mouse is the terminal's: in the app the wheel always scrolls the chat".into(),
        )),
        other => Some(UiCommand::Note(format!(
            "unknown command {other} (type /help)"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commands() {
        assert_eq!(parse("hello"), None);
        assert_eq!(parse("//not a command"), None);
        assert_eq!(
            parse("/plan"),
            Some(UiCommand::Op(Op::SetMode {
                mode: PermissionMode::Plan
            }))
        );
        assert_eq!(
            parse("/effort xhigh"),
            Some(UiCommand::Op(Op::SetReasoning {
                level: Some(ReasoningLevel::XHigh)
            }))
        );
        assert_eq!(
            parse("/theme low-light"),
            Some(UiCommand::Theme(Some("low-light".into())))
        );
        assert!(matches!(parse("/frob"), Some(UiCommand::Note(_))));
        assert!(matches!(parse("/mouse off"), Some(UiCommand::Note(_))));
        assert!(is_builtin("/mouse on"));
        assert_eq!(completions("/co").len(), 2);
        assert_eq!(
            parse("# always run cargo fmt"),
            Some(UiCommand::Op(Op::Command {
                command: Command::Remember {
                    text: "always run cargo fmt".into()
                }
            }))
        );
        assert_eq!(parse("#notaheading"), None);
    }

    #[test]
    fn model_switches_the_session_in_place() {
        assert_eq!(
            parse("/model local/granite-4.2-3b"),
            Some(UiCommand::Op(Op::SetModel {
                model: ModelRef::new("local", "granite-4.2-3b")
            }))
        );
        assert_eq!(
            parse("  /model   chatgpt/gpt-6.2-sol "),
            Some(UiCommand::Op(Op::SetModel {
                model: ModelRef::new("chatgpt", "gpt-6.2-sol")
            }))
        );
        let usage = Some(UiCommand::Note("usage: /model <provider/model>".into()));
        assert_eq!(parse("/model"), usage);
        assert_eq!(parse("/model granite"), usage);
        // Listed for help, completion and the palette.
        assert_eq!(completions("/mod").len(), 3);
        assert!(COMMANDS.contains(&("/model", "<provider/model>", "switch this session's model")));
    }

    #[test]
    fn app_switches_and_gui_is_kept_as_its_old_name() {
        for line in ["/app", "/gui", "/tui"] {
            assert_eq!(parse(line), Some(UiCommand::SwitchUi), "{line}");
        }
        assert!(COMMANDS.iter().any(|c| c.0 == "/app"));
        assert!(!COMMANDS.iter().any(|c| c.0 == "/gui"));
    }

    #[test]
    fn builtin_names_are_every_command_parse_knows() {
        for name in BUILTIN {
            match parse(name) {
                Some(UiCommand::Note(n)) => assert!(!n.starts_with("unknown"), "{name}: {n}"),
                other => assert!(other.is_some(), "{name}"),
            }
            assert!(is_builtin(&format!("  {name} with args")), "{name}");
        }
        for (name, _, _) in COMMANDS.iter().filter(|c| c.0.starts_with('/')) {
            assert!(BUILTIN.contains(name), "{name}");
        }
        assert!(matches!(parse("/review"), Some(UiCommand::Note(n)) if n.starts_with("unknown")));
        for line in ["/review", "//help", "help", "# /help", "/helpme"] {
            assert!(!is_builtin(line), "{line}");
        }
        assert_eq!(command_name(" /review a b"), Some("/review"));
        assert!(is_hand_off("/app") && is_hand_off(" /app now"));
        assert!(!is_hand_off("/gui") && !is_hand_off("/tui") && !is_hand_off("/apps"));
    }

    #[test]
    fn bang_runs_a_shell_command() {
        let shell = |command: &str, add_to_context| {
            Some(UiCommand::Op(Op::Command {
                command: Command::RunShell {
                    command: command.into(),
                    add_to_context,
                },
            }))
        };
        assert_eq!(parse("!cargo test"), shell("cargo test", true));
        assert_eq!(parse("  ! git status  "), shell("git status", true));
        assert_eq!(parse("!!ls -la"), shell("ls -la", false));
        assert_eq!(
            parse("!for f in *.rs; do\n  wc -l $f\ndone"),
            shell("for f in *.rs; do\n  wc -l $f\ndone", true)
        );
        assert!(matches!(parse("!"), Some(UiCommand::Note(_))));
        assert!(matches!(parse("!! "), Some(UiCommand::Note(_))));
        assert_eq!(parse("run !this"), None);
    }

    const VECTORS: &str = include_str!("../../../tests/fixtures/ui/slash.json");

    #[test]
    fn the_shared_menu_vectors_pass() {
        let v: serde_json::Value = serde_json::from_str(VECTORS).expect("slash.json parses");
        let strings = |v: &serde_json::Value| -> Vec<String> {
            v.as_array()
                .expect("a list")
                .iter()
                .map(|s| s.as_str().expect("a string").to_string())
                .collect()
        };
        // The names `parse` knows, which the Mac app cannot ask the host for.
        assert_eq!(strings(&v["builtin"]), BUILTIN);
        let w = &v["words"];
        assert_eq!(w["no_match"], NO_MATCH);
        assert_eq!(w["keys"], MENU_KEYS);
        assert_eq!(w["name"], MENU_NAME);
        assert_eq!(w["unknown_hint"], unknown_hint("/xyz"));
        assert_eq!(w["unknown_note"], unknown_note("/xyz"));
        let names: Vec<&str> = COMMANDS
            .iter()
            .map(|c| c.0)
            .filter(|n| n.starts_with('/'))
            .collect();
        assert_eq!(strings(&v["commands"]), names);
        for case in v["rank"].as_array().expect("rank") {
            let query = case["query"].as_str().unwrap();
            let got: Vec<&str> = rank(query, &names, |n| n).into_iter().copied().collect();
            assert_eq!(got, strings(&case["expected"]), "{query:?}");
        }
        for case in v["validity"].as_array().expect("validity") {
            let line = case["line"].as_str().unwrap();
            let user = strings(&case["user"]);
            let user: Vec<&str> = user.iter().map(String::as_str).collect();
            let got = match validity(line, &user) {
                None => "none",
                Some(Validity::Known) => "known",
                Some(Validity::Partial) => "partial",
                Some(Validity::Unknown) => "unknown",
            };
            assert_eq!(got, case["expected"].as_str().unwrap(), "{line:?}");
        }
        for case in v["runs_on_enter"].as_array().expect("runs_on_enter") {
            let (typed, name) = (
                case["typed"].as_str().unwrap(),
                case["name"].as_str().unwrap(),
            );
            assert_eq!(
                runs_on_enter(typed, name),
                case["expected"].as_bool().unwrap(),
                "{typed:?} {name:?}"
            );
        }
    }

    /// A list as the vectors write it: `# heading`, a choice's value (` *` when current),
    /// `(note)`.
    fn arg_lines(m: &ArgMenu) -> Vec<String> {
        m.lines
            .iter()
            .map(|l| match l {
                ArgLine::Heading(h) => format!("# {h}"),
                ArgLine::Choice(c) if c.current => format!("{} *", c.value),
                ArgLine::Choice(c) => c.value.clone(),
                ArgLine::Note { text, .. } => format!("({text})"),
            })
            .collect()
    }

    #[test]
    fn the_shared_argument_vectors_pass() {
        use args::*;
        use low_types::ReasoningControl;
        let v: serde_json::Value = serde_json::from_str(VECTORS).expect("slash.json parses");
        let a = &v["args"];
        let strings = |v: &serde_json::Value| -> Vec<String> {
            v.as_array()
                .expect("a list")
                .iter()
                .map(|s| s.as_str().expect("a string").to_string())
                .collect()
        };
        let w = &a["words"];
        assert_eq!(w["keys"], ARG_KEYS);
        assert_eq!(w["loading"], LOADING);
        assert_eq!(w["current"], CURRENT);
        assert_eq!(w["loads_on_send"], LOADS_ON_SEND);
        assert_eq!(w["sign_in"], SIGN_IN_TO_LIST);
        assert_eq!(w["no_choice"], NO_CHOICE);
        let need = a["need"].as_object().expect("need");
        for name in strings(&v["commands"]) {
            assert!(need.contains_key(&name), "{name} has no need");
        }
        for (name, want) in need {
            let got = match arg_need(name) {
                ArgNeed::None => "none",
                ArgNeed::Optional => "optional",
                ArgNeed::Required => "required",
            };
            assert_eq!(got, want.as_str().unwrap(), "{name}");
        }
        for (name, want) in a["titles"].as_object().expect("titles") {
            assert_eq!(title(name), want.as_str().unwrap(), "{name}");
        }
        for case in a["filter"].as_array().expect("filter") {
            let values = strings(&case["values"]);
            let labels = strings(&case["labels"]);
            let choices = values
                .iter()
                .zip(&labels)
                .map(|(v, l)| Choice {
                    value: v.clone(),
                    label: l.clone(),
                    ..Choice::default()
                })
                .collect();
            let filter = case["filter"].as_str().unwrap();
            let got: Vec<String> = filter_choices(filter, choices)
                .into_iter()
                .map(|c| c.value)
                .collect();
            assert_eq!(got, strings(&case["expected"]), "{filter:?}");
        }
        for case in a["modes"].as_array().expect("modes") {
            let f = ArgFacts {
                auto_allowed: case["auto_allowed"].as_bool().unwrap(),
                mode: case["mode"].as_str().unwrap().parse().unwrap(),
                ..ArgFacts::default()
            };
            let m = arg_menu("/mode", "", &f).unwrap();
            assert_eq!(arg_lines(&m), strings(&case["lines"]));
        }
        for case in a["efforts"].as_array().expect("efforts") {
            let control = case["levels"].as_array().map(|l| {
                ReasoningControl::levels(l.iter().map(|x| x.as_str().unwrap().parse().unwrap()))
            });
            let f = ArgFacts {
                reasoning_control: control.as_ref(),
                reasoning: case["current"].as_str().map(|c| c.parse().unwrap()),
                ..ArgFacts::default()
            };
            let m = arg_menu("/effort", "", &f).unwrap();
            assert_eq!(arg_lines(&m), strings(&case["lines"]), "{case}");
        }
        let f = ArgFacts::default();
        let m = arg_menu("/usage", "", &f).unwrap();
        assert_eq!(arg_lines(&m), strings(&a["usage"]["lines"]));
        for case in a["mouse"].as_array().expect("mouse") {
            let f = ArgFacts {
                mouse: case["on"].as_bool(),
                ..ArgFacts::default()
            };
            let m = arg_menu("/mouse", "", &f).unwrap();
            assert_eq!(arg_lines(&m), strings(&case["lines"]));
        }
        let rows: Vec<low_types::ModelRow> =
            serde_json::from_value(a["model_rows"].clone()).expect("model rows");
        for case in a["models"].as_array().expect("models") {
            let read = case["read"].as_bool().unwrap();
            let mut ms = crate::app::ModelsState::default();
            if read {
                ms.rows = rows.clone();
            }
            ms.rows_read = read;
            let recents = strings(&case["recents"]);
            let f = ArgFacts {
                model: case["model"].as_str().unwrap(),
                models: Some(&ms),
                recents: &recents,
                ..ArgFacts::default()
            };
            let filter = case["filter"].as_str().unwrap();
            let m = arg_menu("/model", filter, &f).unwrap();
            assert_eq!(arg_lines(&m), strings(&case["lines"]), "{filter:?}");
            if let Some(details) = case["details"].as_object() {
                for c in m.choices() {
                    assert_eq!(c.detail, details[&c.value].as_str().unwrap(), "{}", c.value);
                }
            }
        }
    }

    #[test]
    fn attach_detach_and_files() {
        assert_eq!(
            parse("/attach report.pdf --pages 3-5"),
            Some(UiCommand::Attach("report.pdf --pages 3-5".into()))
        );
        assert_eq!(parse("/attach"), Some(UiCommand::Attach(String::new())));
        assert_eq!(parse("/detach 2"), Some(UiCommand::Detach(Some(2))));
        assert_eq!(parse("/detach all"), Some(UiCommand::Detach(None)));
        assert!(matches!(parse("/detach 0"), Some(UiCommand::Note(_))));
        assert_eq!(parse("/files"), Some(UiCommand::Files));
        for c in ["/attach", "/detach", "/files"] {
            assert!(is_builtin(c), "{c}");
            assert_eq!(completions(c).len(), 1, "{c}");
        }
    }
}
