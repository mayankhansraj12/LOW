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
    pub const REVIEW: &str = "Review";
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
    /// A tool row, and a Plan step's call (its activity row in the inspector).
    pub const TOOL: &str = "{verb} {argument}";
    /// A group of read-only steps.
    pub const EXPLORED: &str = "Explored";
    /// The approval card.
    pub const APPROVAL_CARD: &str = "Approval needed: {title}";
    pub const ALLOW_ONCE: &str = "Allow once";
    /// An approval card's session button, whatever its default scope (5.21); the items of
    /// its menu are named by their labels.
    pub const ALLOW_FOR_SESSION: &str = "Allow for this session";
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
    /// A file row; in the Review tab, a file's section (a group).
    pub const FILE: &str = "{path}";
    pub const REVERT_FILE: &str = "Revert this file";
    pub const REVERT_ALL: &str = "Revert all";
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
    pub const LIBRARY: &str = "Library";
    pub const DISCOVER: &str = "Discover";
    pub const ACTIVITY: &str = "Activity";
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

    // The general harness (plan-finish F5).
    /// A queued row's button that steers the running turn with it.
    pub const SEND_NOW: &str = "Send now";
    /// A block's handle in the gutter (a click copies it).
    pub const COPY_REFERENCE: &str = "Copy reference {handle}";
    /// A block's menu items: copy its handle, quote it in the composer.
    pub const COPY_REFERENCE_ITEM: &str = "Copy reference";
    pub const QUOTE_IN_REPLY: &str = "Quote in reply";
    /// A reference chip in prose (a link).
    pub const REFERENCE: &str = "{target}, reference";
    /// The transcript's and the sidebar's menu items.
    pub const FORK_FROM_HERE: &str = "Fork from here";
    pub const FORK: &str = "Fork";
    /// The load sequence (a progress indicator).
    pub const LOADING: &str = "Loading {model}";

    // The Review and Plan tabs and the Usage page (frontier S3).
    /// The hunk bar's Revert.
    pub const REVERT_HUNK: &str = "Revert hunk";
    /// The file header's revert for a file the session created.
    pub const DELETE_FILE: &str = "Delete this file";
    /// The summary's kept count, which goes to the next hunk not kept.
    pub const NEXT_HUNK: &str = "Next hunk to review";
    pub const KEEP_ALL: &str = "Keep all";
    pub const KEEP_FILE: &str = "Keep file";
    /// The hunk bar's Keep (A); pressed when kept.
    pub const KEEP_HUNK: &str = "Keep hunk";
    /// The file header's path, which opens the file at the line.
    pub const OPEN_PATH: &str = "Open {path}";
    /// The file header's counts, which filter to added or removed lines.
    pub const ADDED_LINES: &str = "Added lines";
    pub const REMOVED_LINES: &str = "Removed lines";
    /// A hunk (a group).
    pub const HUNK: &str = "Hunk at line {n}";
    /// A line's comment button: the gutter's (+), C.
    pub const COMMENT_ON_LINE: &str = "Comment on line {n}";
    /// The comment field, and its buttons.
    pub const COMMENT: &str = "Comment";
    pub const SAVE_COMMENT: &str = "Save comment";
    pub const DISCARD_COMMENT: &str = "Discard comment";
    /// Sends the drafts as one message; its value is the count.
    pub const SEND_COMMENTS: &str = "Send comments to LOW";
    /// The tab bar's toggle that gives Review the chat area's width.
    pub const REVIEW_MODE: &str = "Review mode";
    // The design pass's Review (ui-spec.md 6.1.5 and 8.3).
    /// The summary bar's view menu, and its items.
    pub const REVIEW_OPTIONS: &str = "Review options";
    pub const WRAP_LONG_LINES: &str = "Wrap long lines";
    pub const TRIM_INDENT: &str = "Trim shared indentation";
    pub const FOLD_KEPT: &str = "Fold kept hunks";
    pub const EXPAND_ALL: &str = "Expand all";
    pub const GO_TO_FILES: &str = "Go to the file list";
    pub const KEYBOARD_SHORTCUTS: &str = "Keyboard shortcuts";
    /// The file menu's radio group of lines: all, or only the added or removed ones.
    pub const ALL_LINES: &str = "All lines";
    /// The file index (a list).
    pub const FILES: &str = "Files";
    /// A file header's menu.
    pub const FILE_ACTIONS: &str = "File actions";
    /// The file header's revert for a file the session deleted.
    pub const RESTORE_FILE: &str = "Restore this file";
    /// A saved comment's buttons.
    pub const EDIT_COMMENT: &str = "Edit comment";
    pub const DELETE_COMMENT: &str = "Delete comment";
    /// The send bar's popover of drafts.
    pub const DRAFTS: &str = "Drafts";
    /// Review mode's way back.
    pub const BACK_TO_CHAT: &str = "Back to chat";
    /// Review mode's layout control (a radio group) and its radios.
    pub const DIFF_LAYOUT: &str = "Diff layout";
    pub const UNIFIED: &str = "Unified";
    pub const SPLIT: &str = "Split";
    /// A to-do row's hover menu in the Plan tab.
    pub const STEP_ACTIONS: &str = "Step actions";
    /// "+ Add a step…", and the field it opens.
    pub const ADD_STEP: &str = "Add a step";
    pub const STEP: &str = "Step";
    /// The Plan tab's foot.
    pub const REVISE_PLAN: &str = "Ask LOW to revise the plan";
    /// The Usage tiles (buttons that set the chart's metric).
    pub const SPEND: &str = "Spend";
    pub const TOKENS: &str = "Tokens";
    pub const CACHE: &str = "Cache";
    pub const SPEED: &str = "Speed";
    pub const WORK: &str = "Work";
    /// The chart's metric (a radio group) and its radios; Tokens and Cache are named above.
    pub const CHART: &str = "Chart";
    pub const COST: &str = "Cost";
    pub const REQUESTS: &str = "Requests";
    /// The chart's stacking (a radio group) and its radios; Model is named above.
    pub const STACK_BY: &str = "Stack by";
    pub const STACK_NONE: &str = "None";
    pub const STACK_PROJECT: &str = "Project";
    pub const STACK_KIND: &str = "Kind";
    /// The chart's legend (a list) and its series (toggle buttons).
    pub const LEGEND: &str = "Legend";
    pub const SERIES: &str = "{series}";
    /// Where it went (a list) and its bars (buttons).
    pub const WHERE_IT_WENT: &str = "Where it went";
    pub const WHERE_ROW: &str = "{label}";
    /// The calendar of days (an image, one focus stop).
    pub const WHEN_YOU_WORK: &str = "When you work";
    /// The Cache health card (a group).
    pub const CACHE_HEALTH: &str = "Cache health";
    /// A session's waterfall (an image).
    pub const WATERFALL: &str = "Requests of this session";
    /// A block's menu: a link to the block (`low://session/<id>#6.3`).
    pub const COPY_LINK: &str = "Copy link";
    /// An answer's menu and its line's button.
    pub const COPY_REPLY: &str = "Copy reply";
    /// A tool call's menu.
    pub const COPY_OUTPUT: &str = "Copy output";
    /// The Context tab's menu.
    pub const MORE_CONTEXT_ACTIONS: &str = "More context actions";
    /// The Changes tab's notice: "1 file", "3 files".
    pub const FILES_CHANGED: &str = "{files} changed · Show";
    /// The Library's last tile.
    pub const ADD_A_MODEL: &str = "Add a model";
    /// The sidebar foot's transfers row, and its tray.
    pub const DOWNLOADS: &str = "Downloads";
    /// The model detail panel's close.
    pub const CLOSE_DETAILS: &str = "Close details";
    /// The model detail panel's context sizes (a radio group).
    pub const CONTEXT_SIZE: &str = "Context size";
    /// A settings row's info button, and its popover.
    pub const ABOUT_ROW: &str = "About {label}";
    /// The Providers page's add tiles (a group).
    pub const ADD_A_PROVIDER: &str = "Add a provider";
    /// A Discover model's look-up of its files.
    pub const LOOK_UP_HF: &str = low_view::app::LOOK_UP_HF;
    /// "Add a model from Hugging Face": Discover's button that opens it, the dialog, and
    /// its address field (`low_view::app::hf`).
    pub const ADD_FROM_HF: &str = low_view::words::ADD_FROM_HF;
    pub const HF_DIALOG: &str = low_view::words::HF_TITLE;
    pub const HF_FIELD: &str = low_view::words::HF_FIELD;
    /// A web search's row in the transcript (`low_view::search`).
    pub const WEB_SEARCH: &str = low_view::search::A11Y_ROW;
    /// One of a web search's results, a link.
    pub const WEB_RESULT: &str = low_view::search::A11Y_RESULT;
    /// The pages an answer cited (a group).
    pub const SOURCES: &str = low_view::search::A11Y_SOURCES;
    /// One of them, a link.
    pub const SOURCE: &str = low_view::search::A11Y_SOURCE;
    /// The add menu's first item (5.26).
    pub const ATTACH_FILES: &str = "Attach files";
    /// The tray, and a message's files (a group).
    pub const ATTACHMENTS: &str = low_view::attach::GROUP_NAME;
    /// A file's tile, a sent file's card.
    pub const FILE_TILE: &str = "{file name}, attachment";
    /// A sent image in the gallery.
    pub const FILE_IMAGE: &str = "{file name}, image";
    /// A tile's close.
    pub const REMOVE_FILE: &str = "Remove {file name}";
    /// The gallery's "+2" tile.
    pub const MORE_IMAGES: &str = "Show {n} more images";
    /// The cards' "Show 3 more files".
    pub const MORE_FILES: &str = "Show {n} more files";
    /// A choice row (a group).
    pub const NEEDS_A_CHOICE: &str = "{file name} needs a choice";
    /// The preview sheet (a dialog).
    pub const PREVIEW_OF: &str = "Preview of {file name}";
    /// The preview sheet's buttons.
    pub const PREVIOUS: &str = "Previous";
    pub const NEXT: &str = "Next";
    pub const OPEN_IN_DEFAULT_APP: &str = "Open in the default app";
    pub const CLOSE_PREVIEW: &str = "Close preview";
    /// The Context tab's files (a list), and each row.
    pub const FILES_IN_CONTEXT: &str = "Files in context";
    pub const FILE_ROW: &str = "{file name}";
    /// A file reference's popover (a dialog).
    pub const FILE_PAGE: &str = "{file name}, page {n}";
    /// Sub-agents (ui-spec.md 5.27, 6.1.6): the header's chip and the Agents tab's tree.
    pub const SUB_AGENTS: &str = "Sub-agents";
    /// The inspector's Agents tab and its panel.
    pub const AGENTS: &str = low_view::words::AGENTS;
    /// A sub-agent's row in the tree, its line in the transcript.
    pub const SUB_AGENT: &str = "Sub-agent: {task}";
    /// A batch's step in the transcript.
    pub const N_SUB_AGENTS: &str = "{n} sub-agents";
    /// A turn's row in the tree.
    pub const TURN: &str = "Turn {n}";
    /// The Agents tab's foot, a sub-agent row's menu.
    pub const STOP_AGENT: &str = low_view::words::STOP_AGENT;
    pub const SHOW_IN_CHAT: &str = low_view::words::SHOW_IN_CHAT;
    pub const SHOW_IN_AGENTS: &str = low_view::words::SHOW_IN_AGENTS;
    pub const OPEN_LOG: &str = low_view::words::OPEN_LOG;
    /// The approval card's queue badge.
    pub const NEXT_REQUEST: &str = low_view::words::NEXT_REQUEST;
    /// What opens the sub-agent sheet (ui-spec.md 6.18): the Agents tab's foot, a sub-agent
    /// line's menu, the report card's foot.
    pub const OPEN_TRANSCRIPT: &str = low_view::words::OPEN_TRANSCRIPT;
    /// The sub-agent sheet's transcript (a list); the sheet itself is a dialog named
    /// [`SUB_AGENT`].
    pub const SUB_AGENT_CONVERSATION: &str = low_view::words::SHEET_CONVERSATION;
    /// The sub-agent sheet's head: the turn's previous and next sub-agent, and its close.
    pub const PREVIOUS_AGENT: &str = low_view::words::PREVIOUS_AGENT;
    pub const NEXT_AGENT: &str = low_view::words::NEXT_AGENT;
    pub const CLOSE_AGENT_SHEET: &str = low_view::words::CLOSE_AGENT_SHEET;

    /// Every name, in the order of `tests/fixtures/ui/a11y-names.txt`.
    pub const ALL: [&str; 201] = [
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
        REVIEW,
        MORE_ACTIONS,
        CONVERSATION,
        YOU,
        LOW,
        REASONING,
        TOOL,
        EXPLORED,
        APPROVAL_CARD,
        ALLOW_ONCE,
        ALLOW_FOR_SESSION,
        DENY,
        STOP_TURN,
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
        NEXT_HUNK,
        REVIEW_OPTIONS,
        KEEP_ALL,
        REVERT_ALL,
        WRAP_LONG_LINES,
        TRIM_INDENT,
        FOLD_KEPT,
        EXPAND_ALL,
        GO_TO_FILES,
        REVIEW_MODE,
        KEYBOARD_SHORTCUTS,
        ALL_LINES,
        ADDED_LINES,
        REMOVED_LINES,
        FILES,
        FILE,
        OPEN_PATH,
        FILE_ACTIONS,
        KEEP_FILE,
        KEEP_HUNK,
        REVERT_FILE,
        REVERT_HUNK,
        DELETE_FILE,
        RESTORE_FILE,
        HUNK,
        DIFF,
        COMMENT_ON_LINE,
        COMMENT,
        SAVE_COMMENT,
        DISCARD_COMMENT,
        EDIT_COMMENT,
        DELETE_COMMENT,
        SEND_COMMENTS,
        DRAFTS,
        BACK_TO_CHAT,
        DIFF_LAYOUT,
        UNIFIED,
        SPLIT,
        TODO_ITEM,
        STEP_ACTIONS,
        ADD_STEP,
        STEP,
        REVISE_PLAN,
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
        LIBRARY,
        DISCOVER,
        ACTIVITY,
        THIS_COMPUTER,
        MODEL_CARD,
        PROVIDER,
        USE_CHATGPT_PLAN,
        REMEMBER,
        SEND_NOW,
        COPY_REFERENCE,
        COPY_REFERENCE_ITEM,
        QUOTE_IN_REPLY,
        REFERENCE,
        FORK_FROM_HERE,
        FORK,
        LOADING,
        SPEND,
        TOKENS,
        CACHE,
        SPEED,
        WORK,
        CHART,
        COST,
        REQUESTS,
        STACK_BY,
        STACK_NONE,
        STACK_PROJECT,
        STACK_KIND,
        LEGEND,
        SERIES,
        WHERE_IT_WENT,
        WHERE_ROW,
        WHEN_YOU_WORK,
        CACHE_HEALTH,
        WATERFALL,
        COPY_LINK,
        COPY_REPLY,
        COPY_OUTPUT,
        MORE_CONTEXT_ACTIONS,
        FILES_CHANGED,
        ADD_A_MODEL,
        DOWNLOADS,
        CLOSE_DETAILS,
        CONTEXT_SIZE,
        ABOUT_ROW,
        ADD_A_PROVIDER,
        LOOK_UP_HF,
        ADD_FROM_HF,
        HF_DIALOG,
        HF_FIELD,
        WEB_SEARCH,
        WEB_RESULT,
        SOURCES,
        SOURCE,
        ATTACH_FILES,
        ATTACHMENTS,
        FILE_TILE,
        FILE_IMAGE,
        REMOVE_FILE,
        MORE_IMAGES,
        MORE_FILES,
        NEEDS_A_CHOICE,
        PREVIEW_OF,
        PREVIOUS,
        NEXT,
        OPEN_IN_DEFAULT_APP,
        CLOSE_PREVIEW,
        FILES_IN_CONTEXT,
        FILE_ROW,
        FILE_PAGE,
        SUB_AGENTS,
        AGENTS,
        SUB_AGENT,
        N_SUB_AGENTS,
        TURN,
        STOP_AGENT,
        SHOW_IN_CHAT,
        SHOW_IN_AGENTS,
        OPEN_LOG,
        NEXT_REQUEST,
        OPEN_TRANSCRIPT,
        SUB_AGENT_CONVERSATION,
        PREVIOUS_AGENT,
        NEXT_AGENT,
        CLOSE_AGENT_SHEET,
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

/// The names of "Add a model from Hugging Face" (`low_view::app::hf`): the shared words of
/// `low_view::words`, so the terminal, this app and the Mac app name its parts alike. The
/// button, the dialog and the field are rows of 8.3's table ([`names`]).
pub mod hf {
    /// Discover's button that opens the dialog.
    pub const ADD_FROM_HF: &str = super::names::ADD_FROM_HF;
    /// The dialog.
    pub const DIALOG: &str = super::names::HF_DIALOG;
    /// Its address field.
    pub const FIELD: &str = super::names::HF_FIELD;
    /// Its main action before the files are listed.
    pub const LOOK_UP: &str = low_view::words::LOOK_UP;
    /// Its other action when opened from the Library.
    pub const ADD_GGUF: &str = low_view::words::ADD_GGUF;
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
        assert_eq!(tabs, [names::LIBRARY, names::DISCOVER, names::ACTIVITY]);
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
