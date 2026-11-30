//! Slash commands, `# note` and `!command` typed in the composer.

use low_types::{Command, ModelRef, Op, PermissionMode, ReasoningLevel};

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
    "/usage",
    "/pin",
    "/unpin",
    "/memory",
    "/skills",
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
        "/attach" => Some(UiCommand::Attach(arg.to_string())),
        "/detach" => match arg {
            "all" => Some(UiCommand::Detach(None)),
            n => match n.parse::<u32>() {
                Ok(n) if n >= 1 => Some(UiCommand::Detach(Some(n))),
                _ => Some(UiCommand::Note("usage: /detach <number>|all".into())),
            },
        },
        "/files" => Some(UiCommand::Files),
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
        assert_eq!(completions("/mod").len(), 2);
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
