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

    /// Every name, in the order of `tests/fixtures/ui/a11y-names.txt`.
    pub const ALL: [&str; 62] = [
        NEW_SESSION,
        SEARCH_SESSIONS,
        FILTER_SESSIONS,
        SESSIONS,
        PROJECT,
        SESSION,
        LOCAL_MODEL,
        STOP_MODEL,
        LOCAL_MODELS,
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
        QUESTION_CARD,
        QUESTION_OPTION,
        MESSAGE,
        ADD,
        PERMISSION_MODE,
        MODEL,
        REASONING_EFFORT,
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
