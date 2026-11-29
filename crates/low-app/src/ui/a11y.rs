//! Accessible names and announcements (ui-spec.md 8.3).
//!
//! [`names`] holds the fixed names that tests on both platforms look elements up by; it
//! has exactly the lines of `tests/fixtures/ui/a11y-names.txt`. Braces mark the parts that
//! vary; [`names::fill`] puts the values in.
//!
//! [`announce`] queues something to be said without the user asking: one hidden status
//! node, polite or assertive, whose text is the last announcement. [`live_region`] puts
//! that node in the tree and is called once a frame.

use egui::accesskit::{Live, Role};
use egui::{Context, Id};

/// The names of ui-spec.md 8.3, in the order of the fixture.
pub mod names {
    pub const NEW_SESSION: &str = "New session";
    pub const SEARCH_SESSIONS: &str = "Search sessions";
    /// The sidebar's filter button, which opens its menu.
    pub const FILTER_SESSIONS: &str = "Filter sessions";
    pub const SESSIONS: &str = "Sessions";
    /// A project row.
    pub const PROJECT: &str = "{name}, project";
    /// A session row.
    pub const SESSION: &str = "{title}";
    pub const LOCAL_MODEL: &str = "Local model {name}";
    /// Stop a local model's server: the sidebar foot's model row, the inspector's Model tab.
    pub const STOP_MODEL: &str = "Stop model";
    pub const LOCAL_MODELS: &str = "Local models";
    /// The navigation row to the Usage screen, and the screen.
    pub const USAGE: &str = "Usage";
    pub const SETTINGS: &str = "Settings";
    pub const SIDEBAR: &str = "Sidebar";
    pub const INSPECTOR: &str = "Inspector";
    /// The grip on the sidebar's line.
    pub const RESIZE_SIDEBAR: &str = "Resize sidebar";
    /// The grip on the inspector's line.
    pub const RESIZE_INSPECTOR: &str = "Resize inspector";
    /// The view switch (a radio group).
    pub const VIEW: &str = "View";
    pub const RICH: &str = "Rich";
    pub const TERMINAL: &str = "Terminal";
    pub const CHANGES: &str = "Changes";
    pub const MORE_ACTIONS: &str = "More actions";
    /// The transcript.
    pub const CONVERSATION: &str = "Conversation";
    /// A user message.
    pub const YOU: &str = "You";
    /// An assistant message.
    pub const LOW: &str = "LOW";
    /// The sidebar's brand row (a status): its value is the light in words
    /// (`low_view::brand::Light::words`).
    pub const BRAND: &str = LOW;
    pub const REASONING: &str = "Reasoning";
    /// A tool row.
    pub const TOOL: &str = "{verb} {argument}";
    /// A group of read-only steps.
    pub const EXPLORED: &str = "Explored";
    /// The approval card.
    pub const APPROVAL_CARD: &str = "Approval needed: {title}";
    pub const ALLOW_ONCE: &str = "Allow once";
    pub const ALWAYS_ALLOW: &str = "Always allow";
    pub const DENY: &str = "Deny";
    pub const STOP_TURN: &str = "Stop turn";
    /// An approval card's session button: its rule for this session (5.21).
    pub const ALLOW_FOR_SESSION: &str = "Allow for this session";
    /// The tool item of its menu: every call of the tool this session.
    pub const ALLOW_TOOL: &str = "Allow every {tool} call this session";
    /// The question card.
    pub const QUESTION_CARD: &str = "LOW asks: {question}";
    /// An option of the question card.
    pub const QUESTION_OPTION: &str = "{n}: {option}";
    /// The composer's text.
    pub const MESSAGE: &str = "Message";
    pub const ADD: &str = "Add";
    pub const PERMISSION_MODE: &str = "Permission mode";
    pub const MODEL: &str = "Model";
    pub const REASONING_EFFORT: &str = "Reasoning effort";
    /// The mode menu's last item and the confirmation dialog's button (6.15).
    pub const ALLOW_EVERYTHING: &str = "Allow everything";
    /// The header chip while the mode is on: a click returns to Ask.
    pub const STOP_ALLOWING_EVERYTHING: &str = "Stop allowing everything";
    pub const SEND: &str = "Send";
    pub const STOP: &str = "Stop";
    /// A queued message's button that takes it back before it is sent.
    pub const TAKE_BACK: &str = "Take back";
    /// The plan strip.
    pub const PLAN: &str = "Plan";
    /// The chat status line.
    pub const STATUS_LINE: &str = "{its text}";
    /// The context meter.
    pub const CONTEXT: &str = "Context";
    pub const JUMP_TO_LATEST: &str = "Jump to latest";
    pub const APPROVAL_NEEDED: &str = "Approval needed";
    pub const QUESTION_WAITING: &str = "Question waiting";
    /// A file row.
    pub const FILE: &str = "{path}";
    pub const REVERT_FILE: &str = "Revert this file";
    pub const REVERT_ALL: &str = "Revert all";
    pub const MARK_REVIEWED: &str = "Mark as reviewed";
    pub const DIFF: &str = "Diff of {path}";
    /// A to-do item.
    pub const TODO_ITEM: &str = "{text}";
    /// The memory-fit bar.
    pub const MEMORY: &str = "Memory";
    /// A progress bar.
    pub const PROGRESS: &str = "{what it measures}";
    /// The spinner.
    pub const WORKING: &str = "Working";
    pub const FITS: &str = "Fits";
    pub const TIGHT: &str = "Tight";
    pub const TOO_BIG: &str = "Too big";
    pub const COMMAND_PALETTE: &str = "Command palette";
    /// The palette's text field.
    pub const SEARCH: &str = "Search";
    /// The palette's list.
    pub const RESULTS: &str = "Results";
    /// The terminal grid.
    pub const TERMINAL_VIEW: &str = "Terminal view";
    /// Settings' first navigation row, back to the workspace (egui only).
    pub const BACK_TO_SESSIONS: &str = "Back to sessions";
    /// The settings sections, in their order; "Local models" and "Context" are named above.
    pub const GENERAL: &str = "General";
    pub const APPEARANCE: &str = "Appearance";
    pub const PROVIDERS: &str = "Providers";
    pub const PERMISSIONS: &str = "Permissions";
    pub const MCP_SERVERS: &str = "MCP servers";
    pub const KEYBINDINGS: &str = "Keybindings";
    pub const PROJECTS: &str = "Projects";
    pub const ADVANCED: &str = "Advanced";
    pub const ABOUT: &str = "About";
    pub const SEARCH_SETTINGS: &str = "Search settings";
    /// Settings › Permissions: forget the Allow everything confirmations.
    pub const FORGET_CONFIRMATIONS: &str = "Forget confirmations";
    /// The onboarding stepper (a group).
    pub const STEPPER: &str = "Step {n} of 3";
    /// The model manager's view switch (a radio group) and its radios.
    pub const LOCAL_MODELS_VIEW: &str = "Local models view";
    pub const INSTALLED: &str = "Installed";
    pub const CATALOG: &str = "Catalog";
    pub const DOWNLOADS: &str = "Downloads";
    pub const RUNNING: &str = "Running";
    /// The machine card (a group).
    pub const THIS_COMPUTER: &str = "This computer";
    /// A model card (a group).
    pub const MODEL_CARD: &str = "{model id}";
    /// A provider row in Settings › Providers (a group).
    pub const PROVIDER: &str = "{provider}";
    /// The ChatGPT offer card (a group).
    pub const USE_CHATGPT_PLAN: &str = "Use your ChatGPT plan";
    /// Send, while the composer holds a `# ` note.
    pub const REMEMBER: &str = "Remember";

    /// Every name, in the order of `tests/fixtures/ui/a11y-names.txt`.
    pub const ALL: [&str; 90] = [
        NEW_SESSION,
        SEARCH_SESSIONS,
        FILTER_SESSIONS,
        SESSIONS,
        PROJECT,
        SESSION,
        LOCAL_MODEL,
        STOP_MODEL,
        LOCAL_MODELS,
        USAGE,
        SETTINGS,
        SIDEBAR,
        INSPECTOR,
        RESIZE_SIDEBAR,
        RESIZE_INSPECTOR,
        VIEW,
        RICH,
        TERMINAL,
        CHANGES,
        MORE_ACTIONS,
        CONVERSATION,
        YOU,
        LOW,
        REASONING,
        TOOL,
        EXPLORED,
        APPROVAL_CARD,
        ALLOW_ONCE,
        ALWAYS_ALLOW,
        DENY,
        STOP_TURN,
        ALLOW_FOR_SESSION,
        ALLOW_TOOL,
        QUESTION_CARD,
        QUESTION_OPTION,
        MESSAGE,
        ADD,
        PERMISSION_MODE,
        MODEL,
        REASONING_EFFORT,
        ALLOW_EVERYTHING,
        STOP_ALLOWING_EVERYTHING,
        SEND,
        STOP,
        TAKE_BACK,
        PLAN,
        STATUS_LINE,
        CONTEXT,
        JUMP_TO_LATEST,
        APPROVAL_NEEDED,
        QUESTION_WAITING,
        FILE,
        REVERT_FILE,
        REVERT_ALL,
        MARK_REVIEWED,
        DIFF,
        TODO_ITEM,
        MEMORY,
        PROGRESS,
        WORKING,
        FITS,
        TIGHT,
        TOO_BIG,
        COMMAND_PALETTE,
        SEARCH,
        RESULTS,
        TERMINAL_VIEW,
        BACK_TO_SESSIONS,
        GENERAL,
        APPEARANCE,
        PROVIDERS,
        PERMISSIONS,
        MCP_SERVERS,
        KEYBINDINGS,
        PROJECTS,
        ADVANCED,
        ABOUT,
        SEARCH_SETTINGS,
        FORGET_CONFIRMATIONS,
        STEPPER,
        LOCAL_MODELS_VIEW,
        INSTALLED,
        CATALOG,
        DOWNLOADS,
        RUNNING,
        THIS_COMPUTER,
        MODEL_CARD,
        PROVIDER,
        USE_CHATGPT_PLAN,
        REMEMBER,
    ];

    /// Put values into a name's braces: `fill(PROJECT, &[("name", "api-server")])` is
    /// `"api-server, project"`. Braces without a value stay as they are.
    pub fn fill(template: &str, values: &[(&str, &str)]) -> String {
        let mut out = template.to_string();
        for (key, value) in values {
            out = out.replace(&format!("{{{key}}}"), value);
        }
        out
    }
}

/// How soon an announcement interrupts (ui-spec.md 8.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Urgency {
    /// Said when the screen reader is idle.
    WhenIdle,
    /// Said at once.
    AtOnce,
}

fn live_id() -> Id {
    Id::unique("low-announcement")
}

/// Say `text` without the user asking, e.g. "Approval needed: edit tests/parser.rs".
pub fn announce(ctx: &Context, text: impl Into<String>, urgency: Urgency) {
    let text = text.into();
    ctx.data_mut(|d| d.insert_temp(live_id(), (text, urgency)));
}

/// The last announcement, if any.
pub fn last_announcement(ctx: &Context) -> Option<(String, Urgency)> {
    ctx.data(|d| d.get_temp::<(String, Urgency)>(live_id()))
}

/// The hidden status node that carries announcements: a live region whose value is the
/// last one. Call once a frame.
pub fn live_region(ctx: &Context) {
    let (text, urgency) = last_announcement(ctx).unwrap_or((String::new(), Urgency::WhenIdle));
    ctx.accesskit_node_builder(live_id(), |node| {
        node.set_role(Role::Status);
        node.set_live(match urgency {
            Urgency::WhenIdle => Live::Polite,
            Urgency::AtOnce => Live::Assertive,
        });
        node.set_value(text);
    });
}

#[cfg(test)]
mod tests {
    use super::names;

    const FIXTURE: &str = include_str!("../../../../tests/fixtures/ui/a11y-names.txt");

    #[test]
    fn names_are_exactly_the_lines_of_the_fixture() {
        let lines: Vec<&str> = FIXTURE.lines().filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(names::ALL.to_vec(), lines);
    }

    /// Words the shared view model draws are the names of 8.3 (it cannot use these
    /// constants: it is below this crate).
    #[test]
    fn the_view_models_words_are_these_names() {
        use low_view::app::settings::Section;
        use low_view::app::{ModelsTab, Step, chatgpt};
        let sections: Vec<&str> = Section::ALL.iter().map(|s| s.title()).collect();
        assert_eq!(
            sections,
            [
                names::GENERAL,
                names::APPEARANCE,
                names::PROVIDERS,
                names::LOCAL_MODELS,
                names::PERMISSIONS,
                names::MCP_SERVERS,
                names::KEYBINDINGS,
                names::CONTEXT,
                names::PROJECTS,
                names::ADVANCED,
                names::ABOUT,
            ]
        );
        let tabs: Vec<&str> = ModelsTab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(
            tabs,
            [
                names::INSTALLED,
                names::CATALOG,
                names::DOWNLOADS,
                names::RUNNING
            ]
        );
        assert_eq!(chatgpt::CARD_TITLE, names::USE_CHATGPT_PLAN);
        assert_eq!(
            names::fill(names::STEPPER, &[("n", "1")]),
            format!("Step 1 of {}", Step::COUNT)
        );
        let note = low_view::format::composer(&low_view::format::ComposerState {
            text: "# run cargo fmt first",
            ..Default::default()
        });
        assert_eq!(note.send.map(|s| s.name), Some(names::REMEMBER));
        let plain = low_view::format::composer(&low_view::format::ComposerState {
            text: "hello",
            ..Default::default()
        });
        assert_eq!(plain.send.map(|s| s.name), Some(names::SEND));
    }

    #[test]
    fn braces_take_values() {
        assert_eq!(
            names::fill(names::PROJECT, &[("name", "api-server")]),
            "api-server, project"
        );
        assert_eq!(
            names::fill(names::TOOL, &[("verb", "read"), ("argument", "src/lib.rs")]),
            "read src/lib.rs"
        );
        assert_eq!(names::fill(names::DIFF, &[]), "Diff of {path}");
    }
}
