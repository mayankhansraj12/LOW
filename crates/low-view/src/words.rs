//! Words more than one interface says (plan-tui-settings 4.2 to 4.4).
//!
//! [`SHARED`] holds what both apps already say, each in its own code, moved here unchanged
//! so the terminal reads the same words; `tests/fixtures/ui/words.json` lists them for the
//! Mac to check later. [`NEW`] holds the words the terminal's settings area adds;
//! `tests/fixtures/ui/settings-terminal.json` lists them, so a change shows in a diff.
//!
//! A word with a `{name}` in it is a template: [`fill`] puts the values in.

/// Put `values` into `template`'s `{name}`s: `fill(TRUST, &[("name", "api")])`.
pub fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = template.to_string();
    for (name, value) in values {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

macro_rules! words {
    ($table:ident: $($(#[$m:meta])* $name:ident = $text:expr;)*) => {
        $( $(#[$m])* pub const $name: &str = $text; )*
        /// Every word of this group, by its name.
        pub const $table: &[(&str, &str)] = &[$((stringify!($name), $name)),*];
    };
}

// ---------------------------------------------------------------------------------------
// 4.2: what both apps say, moved here unchanged
// ---------------------------------------------------------------------------------------

words! { SHARED:
    // The sandbox's status line.
    SANDBOX_NOT_CHECKED = "Not checked yet";
    SANDBOX_OFF = "Off";
    SANDBOX_CHECKING = "Checking";
    SANDBOX_VERIFIED = "Verified";
    SANDBOX_FAILED = "The check failed";
    SANDBOX_UNAVAILABLE = "Not available on this computer";
    CHECKED_WHEN = "checked {when}";
    PROBE_PASSED = "Passed · {name}";
    PROBE_FAILED = "Failed · {name} ({detail})";
    CHECK_AGAIN = "Check again";
    CHECKING = "Checking…";
    DETAILS = "Details";
    // Attached files' storage.
    STORAGE = "{size} in {files} files · {unused} are in no chat";
    CLEAN_UP = "Clean up…";
    NO_FILE_UNUSED = "No file is unused.";
    CLEAN_UP_QUESTION = "Remove {n} files that no chat uses ({size})?";
    // The dialogs.
    TRUST = "Trust {name}?";
    TRUST_DETAIL = "The project's own rules and commands will apply.";
    REMOVE_PROJECT = "Remove {name} from LOW?";
    REMOVE_PROJECT_DETAIL = "The folder and its files are not touched.";
    RESET_SHORTCUTS = "Reset all shortcuts?";
    RESET_SHORTCUTS_DETAIL = "Every shortcut goes back to its default.";
    REMOVE_MODEL = "Remove {id}?";
    REMOVE_MODEL_DETAIL = "The {size} file is deleted from this computer.";
    // A very broad folder (docs/trust.md): asked before a chat works in it, in the
    // terminal and in both apps.
    BROAD_HOME = "This is your home folder.";
    BROAD_WIDE = "This is a very broad folder.";
    BROAD_DETAIL = "LOW can read everything in it.";
    USE_SCRATCH = "Use a scratch folder";
    WORK_HERE = "Work here";
    /// The terminal, after "Use a scratch folder".
    SCRATCH_STARTED = "Working in a new scratch folder: {path}";
    /// The terminal, after "Work here".
    WORK_HERE_KEPT = "Working in {path}. LOW won't ask about this folder again.";
    /// `low -p` in a very broad folder: one line on stderr, and the run goes on.
    BROAD_PRINT_HOME = "low: working in your home folder ({path}); LOW can read everything in it";
    BROAD_PRINT_WIDE = "low: working in a very broad folder ({path}); LOW can read everything in it";
    /// The new-session view's line: where the chat works.
    WORKING_IN = "Working in {path}";
    /// Beside it in a scratch folder: pick a folder of the user's instead.
    CHOOSE_FOLDER = "Choose a folder…";
    // Buttons.
    CHECK_NOW = "Check now";
    LOCATE = "Locate…";
    OPEN = "Open";
    OPEN_THEMES_FOLDER = "Open the themes folder";
    OPEN_CONFIG = "Open config.toml";
    OPEN_MODEL_MANAGER = "Open the model manager";
    ADD_FOLDER = "Add a folder…";
    ADD_PROJECT = "Add a project…";
    ADD_KEY = "Add key";
    REPLACE_KEY = "Replace key";
    TEST = "Test";
    TESTING = "Testing…";
    MODELS = "Models";
    USAGE_THIS_MONTH = "Usage this month";
    REMOVE = "Remove…";
    REFRESH = "Refresh";
    RETRY = "Retry";
    EDIT = "Edit";
    SAVE = "Save";
    SAVE_AND_TEST = "Save and test";
    CANCEL = "Cancel";
    SET_KEY = "Set key…";
    REMOVE_KEY = "Remove key";
    REFRESH_TOOLS = "Refresh tools";
    ENABLED = "Enabled";
    SHOW_LOG = "Show log";
    HIDE_LOG = "Hide log";
    // Adding a provider.
    ADD_PROVIDER = "Add a provider";
    TILE_CHATGPT = "ChatGPT plan";
    TILE_ANTHROPIC = "Anthropic key";
    TILE_OPENAI = "OpenAI key";
    TILE_OPENROUTER = "OpenRouter";
    TILE_VENICE = "Venice";
    TILE_SERVER = "A server I run";
    SERVER_NAME = "Name";
    SERVER_NAME_PLACEHOLDER = "lab";
    SERVER_ADDRESS = "Address";
    SERVER_ADDRESS_PLACEHOLDER = "http://10.0.0.5:8000/v1";
    SERVER_KEY = "API key (optional)";
    // Facts.
    INSTALLED_AT = "Installed at {path}";
    HF_TOKEN_SET = "HF_TOKEN is set in your environment";
    HF_TOKEN_UNSET = "Not set. Only gated repositories need it.";
    NOT_FOUND = "not found";
    THEMES_FOLDER = "The themes folder";
    SESSIONS = "Sessions";
    LOGS = "Logs";
    CREDENTIALS_NEVER_OPENED = "The credentials file is never opened from here.";
    ENGINE_RUNNING = "Running";
    ENGINE_INSIDE = "The engine runs inside LOW; it restarts with LOW.";
    COPY_DIAGNOSTICS = "Copy diagnostics";
    RUN_SETUP_AGAIN = "Run setup again";
    DOCUMENTATION = "Documentation";
    SOURCE = "Source";
    REPORT_PROBLEM = "Report a problem";
    LICENCES_NOTE = "The licences of the components bundled with LOW are not listed here yet; each crate's licence is in its own repository.";
    // Skills.
    SKILLS = "Skills";
    SKILL_YOURS = "Yours · {description}";
    SKILL_PROJECT = "This project's · {description}";
    SKILL_OFF_NOTE = "A skill that is off is left out from a session's next context.";
    SKILLS_EMPTY = "No skills yet. A skill is a folder with a SKILL.md in ~/.config/low/skills, or in a trusted project's .low/skills.";
    // Projects.
    NOT_DECIDED = "Not decided yet";
    SHOW_IN_FILE_MANAGER = "Show in the file manager";
    REMOVE_FROM_LOW = "Remove from LOW…";
    PINNED = "Pinned";
    TRUSTED = "Trusted";
    PROJECT_NAME = "Project name";
    NO_PROJECTS = "No projects yet.";
    // Search and shortcuts.
    SEARCH_SETTINGS = "Search settings";
    SEARCH_SHORTCUTS = "Search shortcuts";
    PRESS_KEYS = "Press keys";
    USED_BY = "Used by {title}";
    REPLACE = "Replace";
    RESET_ALL = "Reset all…";
    // The model manager.
    RUN = "Run";
    STOP = "Stop";
    TRY_AGAIN = "Try again";
    BENCHMARK = "Benchmark";
    MAKE_DEFAULT = "Make default";
    BROWSE_CATALOG = "Browse the catalog";
    ADD_GGUF = "Add a .gguf file…";
    ADD_MODEL = "Add a model";
    HOW_TO_INSTALL = "How to install";
    CLEAR_FINISHED = "Clear finished";
    SHOW = "Show";
    DOWNLOAD = "Download";
    DOWNLOAD_SIZE = "Download {size}";
    INSTALLED = "Installed";
    RECOMMENDED = "Recommended";
    SMALL = "Small";
    CODING = "Coding";
    VISION = "Vision";
    NO_LOCAL_MODELS = "No local models yet";
    NO_ACTIVITY = "No activity yet";
    NO_MODEL_MATCHES = "No model matches";
    LOOKING = "Looking at this computer";
    READING_FILES = "Reading the file list";
    CONTEXT_SIZE = "Context size";
    SESSIONS_USING = "Sessions using this model";
    SERVER_LOG = "Server log";
    CLOUD = "Cloud";
    THIS_COMPUTER = "This computer";
    FILES_KEPT_IN = "Files are kept in {dir}.";
    // The model manager's "Add a model from Hugging Face" (`app::hf`).
    ADD_FROM_HF = "Add from Hugging Face…";
    HF_TITLE = "Add a model from Hugging Face";
    HF_WHAT = "Paste a model's Hugging Face address. LOW lists its GGUF files so you can pick one to download.";
    HF_WHERE = "On huggingface.co, open a model's page and copy the address from your browser. Or type owner/name.";
    HF_FOR_EXAMPLE = "For example";
    HF_EXAMPLE_LINK = "https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF";
    HF_EXAMPLE_NAME = "Qwen/Qwen3-VL-4B-Instruct-GGUF";
    HF_GGUF_ONLY = "Only GGUF models work with LOW's local runner. Their names usually end in -GGUF.";
    HF_FIELD = "Hugging Face address";
    HF_PLACEHOLDER = "huggingface.co/owner/name, or owner/name";
    HF_NOT_ADDRESS = "That isn't a Hugging Face model address";
    HF_LOOKING = "Looking up…";
    HF_FILES = "{n} GGUF files";
    HF_FILES_ONE = "1 GGUF file";
    HF_PICK = "Pick a file, then Download.";
    HF_NO_GGUF = "{repo} has no GGUF files, so LOW can't run it. Look for a version whose name ends in -GGUF.";
    HF_NO_REPO = "Hugging Face has no public model at {repo}. Check the address; a private or gated model needs a Hugging Face token (Settings › Local models).";
    HF_NO_FILE = "{repo} has no file that matches. Paste the model's page instead.";
    HF_UNREACHABLE = "Couldn't reach Hugging Face. Check your connection, then try again.";
    HF_PASTE = "Paste with {keys}";
    LOOK_UP = "Look up";
    // Usage.
    RANGE_TODAY = "Today";
    RANGE_7_DAYS = "7 days";
    RANGE_30_DAYS = "30 days";
    RANGE_YEAR = "Year";
    RANGE_ALL = "All";
    EXPORT = "Export…";
    EXPORT_ROWS_CSV = "Rows as CSV";
    EXPORT_ROWS_JSON = "Rows as JSON";
    EXPORT_REQUESTS_CSV = "Requests as CSV";
    EXPORT_REQUESTS_JSON = "Requests as JSON";
    PRICES = "Prices…";
    OPEN_FOLDER = "Open folder";
    CURRENT_PRICES = "Current prices";
    GROUP_BY = "Group by";
    STACK_BY = "Stack by";
    NONE = "None";
    WHERE_IT_WENT = "Where it went";
    WHEN_YOU_WORK = "When you work";
    CACHE_HEALTH = "Cache health";
    WHAT_IS_THIS = "What is this?";
    NOT_IN_TOTAL = "Not in the total";
    SEE_LIMITS = "See your limits";
    ADD_PRICE = "Add a price…";
    COPY = "Copy";
    SHOW_MORE = "Show more";
    SHOW_EARLIER = "Show earlier";
    COPY_RESUME = "Copy resume command";
    OPEN_SESSION = "Open session";
    BACK_TO_USAGE = "‹ Usage";
    REQUESTS = "Requests";
    NO_USAGE = "No usage yet";
    // Sub-agents (the plan for parallel sub-agents, 4.13): "sub-agent" is the thing,
    // "Agents" the place. `{n}`, `{m}`, `{task}`, `{why}`, `{limit}`, `{title}`,
    // `{tokens}`, `{money}` are filled.
    AGENTS = "Agents";
    AGENTS_SHOW = "Show agents";
    SUB_AGENT_ONE = "1 sub-agent";
    SUB_AGENT_MANY = "{n} sub-agents";
    SUB_AGENT_TITLE = "Sub-agent · {task}";
    SUB_AGENT_NAME = "Sub-agent: {task}";
    /// [`low_types::AgentCounts::working_words`] says these; a test pins them to it.
    AGENTS_WORKING_ONE = "1 sub-agent working";
    AGENTS_WORKING_MANY = "{n} sub-agents working";
    AGENTS_WAITING_YOU = "{n} waiting for you";
    AGENTS_ALL_WAITING = "{n} sub-agents waiting for you";
    AGENTS_ALL_RETRYING = "{n} sub-agents waiting to retry";
    AGENTS_QUEUED = "{n} queued";
    AGENTS_RETRYING = "{n} waiting to retry";
    AGENTS_WORKING_N = "{n} working";
    AGENTS_DONE_N = "{n} done";
    AGENTS_CHIP_WAITING = "{n} waiting";
    AGENTS_CHIP_FAILED = "{n} failed";
    AGENTS_CHIP_STOPPED = "{n} stopped";
    AGENTS_IN_TURNS = "{n} sub-agents in {m} turns";
    AGENTS_IN_ONE_TURN = "{n} sub-agents in 1 turn";
    AGENT_IN_ONE_TURN = "1 sub-agent in 1 turn";
    TURN_N = "Turn {n}";
    AGENT_QUEUED = "queued";
    AGENT_QUEUED_LONG = "queued · starts when one ends";
    AGENT_WAITING = "waiting for approval";
    AGENT_RETRY = "waiting to retry";
    AGENT_RETRY_LINE = "Waiting to retry";
    AGENT_MODEL = "Waiting for the model";
    AGENT_THINKING = "Thinking";
    AGENT_WRITING = "Writing";
    AGENT_COMPACTING = "Compacting";
    AGENT_BASH_TURN = "Waiting for a command to finish";
    AGENT_FAILED = "failed · {why}";
    AGENT_STOPPED = "stopped";
    AGENT_STOPPED_BY = "stopped · {limit}";
    AGENT_NOT_STARTED = "not started · {why}";
    LIMIT_STEPS = "step limit of {n}";
    LIMIT_TIME = "time limit of {n} s";
    LIMIT_TOKENS = "token limit of {n}";
    LIMIT_TURN_TOKENS = "the turn's token limit of {n}";
    LIMIT_TURN_TIME = "the turn's time limit of {n}";
    LIMIT_TURN_COST = "the turn's cost limit of {money}";
    LIMIT_TURN = "stopped with the turn";
    LIMIT_USAGE = "the plan's usage limit";
    LIMIT_TOO_MANY = "more than {n} in one step";
    AGENT_STEPS_TOK = "{n} steps · {tokens} tok";
    AGENT_STEP_TOK = "1 step · {tokens} tok";
    AGENTS_DONE_MIX = "{a} done · {b} failed · {c} stopped";
    EARLIER_STEPS = "Show {n} earlier steps";
    EARLIER_STEP = "Show 1 earlier step";
    TASK = "Task";
    REPORT = "Report";
    SO_FAR = "So far";
    IN_ALL = "In all";
    FACT_STATUS = "Status";
    FACT_STOPPED_BY = "Stopped by";
    FACT_STEPS = "Steps";
    FACT_INPUT = "Input tokens";
    FACT_OUTPUT = "Output tokens";
    FACT_COST = "Cost";
    FACT_SUB_AGENT = "Sub-agent";
    FACT_STEP = "Step";
    FACT_RESULT = "Result";
    STOPPED_BY_STEPS = "the step limit ({n})";
    STOPPED_BY_TIME = "the time limit ({n} s)";
    STOPPED_BY_TOKENS = "the token limit ({n})";
    STOPPED_BY_TURN_TOKENS = "the turn's token limit ({n})";
    STOPPED_BY_TURN_TIME = "the turn's time limit ({n})";
    STOPPED_BY_TURN_COST = "the turn's cost limit ({money})";
    STOPPED_BY_USER = "you";
    STOPPED_BY_TURN = "the turn's stop";
    N_OF_M = "{n} of {m}";
    NEEDS_APPROVAL_FOR = "Needs approval · {title}";
    REVIEW_IN_CHAT = "Review in chat";
    STOP_AGENT = "Stop this sub-agent";
    SHOW_IN_CHAT = "Show in chat";
    OPEN_LOG = "Open log";
    SHOW_IN_AGENTS = "Show in Agents";
    COPY_REPORT = "Copy report";
    NEXT_REQUEST = "Next request";
    AGENTS_EMPTY = "No sub-agents yet";
    AGENTS_EMPTY_LINE = "When LOW hands part of a task to sub-agents, they appear here.";
    AGENTS_OFF_MODEL = "Sub-agents are off for this model";
    AGENTS_OFF_MODEL_LINE = "A model on this computer answers one request at a time, so LOW does not offer it sub-agents.";
    AGENTS_OFF = "Sub-agents are turned off";
    AGENTS_OFF_LINE = "Turn them on in Settings › Advanced › Sub-agents.";
    AGENTS_OPEN_SETTINGS = "Open Settings";
    AGENT_LOG_GONE = "Its steps are not shown: this sub-agent's log was removed. Its report is in the chat.";
    AGENT_STOPPED_SAID = "Stopped {task}.";
    // The sub-agent sheet (ui-spec 6.18): "transcript" is what it shows, "Open transcript"
    // what opens it.
    OPEN_TRANSCRIPT = "Open transcript";
    SHOW_REPORT = "Show report";
    SHEET_LIVE = "Live";
    SHEET_QUEUED = "Queued";
    SHEET_NEEDS_APPROVAL = "Needs approval";
    SHEET_DONE = "Done";
    SHEET_FAILED = "Failed";
    SHEET_STOPPED = "Stopped";
    SHEET_TURN = "Sub-agent · Turn {n}";
    SHEET_STEP = "1 step";
    SHEET_STEPS = "{n} steps";
    SHEET_STEPS_OF = "{n} of {m} steps";
    SHEET_TOKENS = "{tokens} tok";
    SHEET_TOKENS_OF = "{tokens} of {m} tok";
    SHEET_LOADING = "Loading";
    SHEET_QUEUED_LINE = "It starts when another sub-agent finishes.";
    SHEET_NOT_STARTED = "This sub-agent was not started";
    SHEET_LOG_GONE = "Its conversation is not shown: this sub-agent's log was removed. Its report is in the chat.";
    SHEET_FINISHED_SAID = "Sub-agent finished";
    SHEET_FAILED_SAID = "Sub-agent failed";
    SHEET_STOPPED_SAID = "Sub-agent stopped";
    SHEET_CONVERSATION = "Sub-agent conversation";
    PREVIOUS_AGENT = "Previous sub-agent";
    NEXT_AGENT = "Next sub-agent";
    CLOSE_AGENT_SHEET = "Close sub-agent transcript";
    TUI_AGENTS_HINT = "ctrl+g agents";
    TUI_MORE_WAITING = "{n} more waiting · tab shows the next";
    TUI_AGENTS_SMALL = "Make the terminal larger for Agents (40 × 10 at least).";
    // Updating LOW (docs/updates.md): every frontend says these, from Settings' "Check
    // for updates" (`app::settings::updates_view`). `{version}`, `{done}`, `{total}` and
    // `{reason}` are filled; `CHECKING`, `CANCEL`, `TRY_AGAIN` and `COPY` are said too.
    UPDATE = "Update";
    RESTART_NOW = "Restart now";
    WHATS_NEW = "What's new";
    UPDATE_LATEST = "LOW {version} is the latest version.";
    UPDATE_AVAILABLE = "LOW {version} is available.";
    UPDATE_RESTARTS = "LOW restarts when the update is ready.";
    /// After [`UPDATE_RESTARTS`] when the system asks for a password (a .deb).
    UPDATE_PASSWORD = "Your system asks for your password to install it.";
    UPDATE_DOWNLOADING = "Downloading LOW {version}…";
    /// `{done}` and `{total}` in MB with one decimal: `12.4 MB`.
    UPDATE_DOWNLOADING_OF = "Downloading LOW {version}… {done} of {total}";
    UPDATE_VERIFYING = "Checking the download…";
    UPDATE_STAGING = "Getting LOW {version} ready…";
    UPDATE_READY = "LOW {version} is ready. Restart LOW to finish.";
    UPDATE_ON_QUIT = "It is also installed when you quit.";
    /// Then the command, with Copy.
    UPDATE_RUN = "LOW {version} is downloaded. To install it, run:";
    UPDATE_RESTARTING = "Restarting LOW…";
    UPDATE_FAILED = "Could not update: {reason}";
    UPDATE_CHECK_FAILED = "Could not check: {reason}";
    /// The toast after LOW restarted into the update.
    UPDATED = "Updated to LOW {version}.";
    UPDATE_NOT_FINISHED = "LOW could not finish updating to {version}: {reason}";
    UPDATE_NOT_FINISHED_PLAIN = "LOW could not finish updating: {reason}";
    /// The terminal, after `low` quit with an update ready and put it in place.
    UPDATE_INSTALLED = "LOW {version} is installed.";
    // The shell, background commands, command rewind and the sandboxes
    // (plan-windows-shell 2): every interface says these. `{n}`, `{id}`, `{time}`,
    // `{lines}`, `{code}`, `{size}`, `{file}`, `{domain}`, `{why}` and the rest are filled;
    // a count has its own one-word form (`BG_RUNNING_ONE`) where English needs it.
    // The shell (2.1). `{shell}` is `low_types::ShellKind::name` and its version.
    SHELL_LINE = "{shell} · {path}";
    // The classifier's new risk words (2.1), beside the ones it has ("runs as
    // administrator", "deletes broadly", "erases a disk").
    RISK_REGISTRY = "changes the registry";
    RISK_WINDOWS_SETTINGS = "changes Windows settings";
    RISK_TASK_OR_SERVICE = "adds a scheduled task or service";
    RISK_ENCODED_SCRIPT = "runs an encoded script";
    RISK_BACKUPS = "deletes backups or shadow copies";
    RISK_BOOT = "changes how Windows starts";
    RISK_SHUTDOWN = "shuts the computer down";
    /// `{store}`: whose ("Chrome's saved passwords").
    RISK_CREDENTIAL_STORE = "reads a credential store ({store})";
    RISK_SAVED_PASSWORDS = "reads saved passwords";
    // A session's own sandbox (`low_types::SessionSandbox`, `crate::sandbox`): the chip
    // where its mode is shown, in every mode; its tooltip; the Allow everything dialog's
    // line; the mark on a command that ran outside it; the Settings switch with no sandbox.
    SANDBOX_CHIP_ON = "sandbox on";
    SANDBOX_CHIP_ON_NETWORK = "sandbox on · network";
    SANDBOX_CHIP_ON_ALLOWLIST = "sandbox on · allowlist";
    SANDBOX_CHIP_CHECKING = "sandbox checking";
    SANDBOX_CHIP_OFF = "sandbox off";
    SANDBOX_CHIP_UNAVAILABLE = "sandbox unavailable";
    SANDBOX_CHIP_FAILED = "sandbox check failed";
    /// `{network}`: one of the three `SANDBOX_TIP_NET_*`.
    SANDBOX_TIP_ON = "Commands start inside the OS sandbox: they write only in the project and the temporary folders, and {network}.";
    SANDBOX_TIP_NET_OFF = "cannot use the network";
    SANDBOX_TIP_NET_ON = "may use the network";
    SANDBOX_TIP_NET_ALLOWLIST = "reach only the allowed domains, through LOW's proxy";
    SANDBOX_TIP_CHECKING = "The OS sandbox is being checked: the first command waits for it, then starts inside it.";
    SANDBOX_TIP_OFF = "Commands run outside the OS sandbox: it was off when this session opened.";
    SANDBOX_TIP_UNAVAILABLE = "Commands run outside the OS sandbox: there is none here ({why}).";
    SANDBOX_TIP_FAILED = "Commands are refused: the sandbox check failed. Turn the sandbox off in Settings › Permissions, or see low doctor.";
    /// After the tip in Allow everything, with the sandbox on.
    SANDBOX_TIP_LEAVE = "A command the sandbox stops may run again outside it without asking, unless it reads credentials, runs as administrator or runs what LOW cannot read.";
    SANDBOX_TIP_LEAVE_ASKS = "A command that leaves the sandbox asks first.";
    SANDBOX_TIP_NEW_SESSIONS = "Settings have changed since this session opened; the change applies to new sessions.";
    /// The Allow everything dialog's sandbox line. `{network}`: "" or one of
    /// `ALLOW_ALL_NET_*`; `{leave}`: `ALLOW_ALL_LEAVE` or `ALLOW_ALL_LEAVE_ASKS`.
    ALLOW_ALL_SANDBOX_ON = "Sandbox on: commands start inside it and can write only inside this project{network}. {leave}";
    ALLOW_ALL_NET_OFF = " and cannot use the network";
    ALLOW_ALL_NET_ALLOWLIST = " and reach only the allowed domains";
    ALLOW_ALL_LEAVE = "One the sandbox stops may run again outside it without asking, unless it reads credentials, runs as administrator or runs what LOW cannot read.";
    ALLOW_ALL_LEAVE_ASKS = "Leaving the sandbox still asks.";
    ALLOW_ALL_SANDBOX_CHECKING = "Sandbox being checked: commands wait for the check, then start inside it.";
    /// The dialog's warning strip when commands do not run inside the sandbox.
    ALLOW_ALL_SANDBOX_OFF = "Sandbox off: commands can change anything you can";
    ALLOW_ALL_SANDBOX_UNAVAILABLE = "No sandbox on this computer: commands can change anything you can";
    ALLOW_ALL_SANDBOX_FAILED = "Sandbox check failed: commands are refused until it passes";
    /// A command row, in a session whose commands start inside the sandbox, of a command
    /// that ran outside it.
    OUTSIDE_SANDBOX = "outside the sandbox";
    /// Settings › Permissions' switch "Run commands in the OS sandbox" while it is on and
    /// there is no sandbox here.
    SANDBOX_SWITCH_UNAVAILABLE = "On, but there is no sandbox on this computer: commands run unsandboxed";
    // An approval's "for this session" choice, when its grant is more than a pattern
    // (`crate::format::session_grant`). `{pattern}`: the commands that may leave the
    // sandbox (`bash-outside(npm install*)`), `{path}`: the folder or file a read rule
    // names (`read(/srv/data/**)`).
    GRANT_OUTSIDE = "Allow {pattern} outside the sandbox for this session";
    GRANT_OUTSIDE_EXACT = "Allow {pattern} outside the sandbox, and this command, for this session";
    GRANT_EXACT = "Allow this command for this session";
    GRANT_READ = "Allow reading {path} for this session";
    // The Windows sandbox and the readers (2.2).
    /// The sandbox's status on Windows: why there is none. The restricted-token sandbox
    /// did not hold (the Windows spike), so Windows commands run in a Job object only.
    SANDBOX_NONE_WINDOWS = "LOW has no OS sandbox on Windows yet";
    /// What the status says to do when there is no sandbox.
    SANDBOX_UNSANDBOXED = "Commands run unsandboxed; auto mode needs --dangerously-auto.";
    /// After [`SANDBOX_UNSANDBOXED`] on Windows.
    SANDBOX_WSL = "For full isolation, run LOW inside WSL 2.";
    /// Settings › Permissions › Sandbox › Details; `SandboxStatus.readers` beside it.
    READERS = "Attached-file readers";
    READERS_UNSANDBOXED = "no sandbox (the process boundary only): {why}";
    // Background commands (2.3).
    BG_SECTION = "Background commands";
    BG_SECTION_RUNNING = "Background commands · {n} running";
    /// The status line and the sidebar's second line.
    BG_RUNNING_ONE = "1 background command running";
    BG_RUNNING_MANY = "{n} background commands running";
    /// A row's state: `{time}` is how long it ran (`3:12`), `{lines}` `LINES_N` or
    /// `LINES_ONE`.
    PROC_RUNNING = "running · {time} · {lines}";
    PROC_EXITED = "exited 0 · {time}";
    PROC_FAILED = "exit code {code} · {time}";
    PROC_STOPPED = "stopped";
    PROC_STOPPED_CLOSED = "stopped when the session closed";
    LINES_N = "{n} lines";
    LINES_ONE = "1 line";
    /// The `bash` row that started one: its detail, and its card.
    PROC_STARTED = "started · {id}";
    /// The `bash` row of a call the user moved to the background.
    PROC_MOVED = "background · {id}";
    STARTED_IN_BACKGROUND = "Started in the background · {id}";
    SHOW_OUTPUT = "Show output";
    COPY_COMMAND = "Copy command";
    STOP_ALL = "Stop all";
    /// The detail's heads and its output.
    PROC_COMMAND = "Command";
    PROC_FACT_OUTPUT = "Output";
    HIDE_OUTPUT = "Hide output";
    NO_OUTPUT_YET = "No output yet.";
    /// `{reason}`: why the log could not be read.
    OUTPUT_UNREADABLE = "Could not read the output: {reason}";
    /// Under the output's tail when there was more before it.
    EARLIER_OUTPUT_IN_LOG = "Earlier output is in the log.";
    /// Said after Copy command (`y` in the terminal).
    COPIED_COMMAND = "Copied the command.";
    /// Said after Stop and Stop all.
    PROC_STOPPED_SAID = "Stopped";
    /// A running command's card ([`low_types::Op::BackgroundCall`]).
    KEEP_RUNNING_IN_BACKGROUND = "Keep running in the background";
    /// The approval card's line for `bash` with `background`.
    BG_APPROVAL_LINE = "Runs in the background until you stop it or the session closes.";
    /// Closing a session, or quitting, while some run.
    CLOSE_WITH_BG_ONE = "This session has 1 background command running. Closing it stops it.";
    CLOSE_WITH_BG_MANY = "This session has {n} background commands running. Closing it stops them.";
    CLOSE_AND_STOP = "Close and stop";
    STOPPED_BG_ONE = "Stopped 1 background command.";
    STOPPED_BG_MANY = "Stopped {n} background commands.";
    /// Settings › Advanced.
    COMMAND_TIME_LIMIT = "A command's time limit";
    COMMAND_LONGEST = "The longest a command may ask for";
    // Rewind that covers commands (2.4).
    PREPARING_REWIND = "preparing rewind…";
    /// `{n}`: `[rewind] max_files`, written with a thousands separator (`20,000`).
    COMMANDS_NOT_TRACKED = "Changes made by commands are not tracked in this project: it has more than {n} files that are not ignored. Rewind and Review cover edits only.";
    /// `{time}`: `[rewind] max_scan_ms` in seconds (`1.5 s`).
    COMMANDS_NOT_TRACKED_SLOW = "Changes made by commands are not tracked in this project: looking through its files takes longer than {time}. Rewind and Review cover edits only.";
    BY_A_COMMAND = "by a command";
    /// A file only commands changed, more than one.
    BY_N_COMMANDS = "by {n} commands";
    EDITS_N = "{n} edits";
    EDITS_ONE = "1 edit";
    COMMANDS_N = "{n} commands";
    COMMANDS_ONE = "1 command";
    FILES_N = "{n} files";
    FILES_ONE = "1 file";
    TOO_LARGE_TO_KEEP = "Changed by a command; too large to keep ({size}), so it cannot be reverted.";
    /// The rewind dialog's lines: `{commands}` is `COMMANDS_N` or `COMMANDS_ONE`, `{files}`
    /// `FILES_N` or `FILES_ONE`.
    REWIND_ALSO_UNDOES = "Also undoes what {commands} changed ({files}).";
    REWIND_STOPS_ONE = "Stops 1 background command started after this message.";
    REWIND_STOPS_MANY = "Stops {n} background commands started after this message.";
    REWIND_CANNOT_PUT_BACK = "Cannot be put back: {file} (too large to keep, {size}).";
    /// `{error}`: why it could not be put back.
    REWIND_CANNOT_PUT_BACK_ERROR = "Cannot be put back: {file} ({error}).";
    REWIND_NOT_IGNORED = "Not undone: build output and other ignored files.";
    REWIND_GIT_MOVED = "A command in this range made a commit or changed the branch. Rewind puts the files back but does not change git history.";
    REWOUND_RESTORED_ONE = "restored 1 file. What it held is kept with this session.";
    REWOUND_RESTORED_MANY = "restored {n} files. What they held is kept with this session.";
    COULD_NOT_RESTORE_IN_USE = "could not restore {file} (in use by another program)";
    // The network allowlist (2.5).
    ALLOW_DOMAIN_QUESTION = "Let sandboxed commands reach {domain}?";
    ALLOW_ONCE = "Allow once";
    FOR_THIS_SESSION = "For this session";
    DENY = "Deny";
    ALLOWED_DOMAIN = "Allowed {domain} for this session. To always allow it: Settings › Permissions › Sandbox.";
    ALLOWLIST_NEEDS_BWRAP = "The allowlist needs bubblewrap.";
    ALLOWLIST_NOT_ON_WINDOWS = "The allowlist is not available on Windows yet: this sandbox cannot hold commands to the proxy.";
    /// `low doctor` and the Sandbox page's status.
    NETWORK_ALLOWLIST = "network allowlist ({sets} sets, {domains} domains)";
    /// The registry sets, as Settings offers them; GitHub with its line.
    SET_RUST = "Rust";
    SET_NPM = "npm";
    SET_PYTHON = "Python";
    SET_GO = "Go";
    SET_MAVEN = "Maven";
    SET_RUBYGEMS = "RubyGems";
    SET_NUGET = "NuGet";
    SET_GITHUB = "GitHub";
    SET_GITHUB_NOTE = "GitHub can also receive data";
    // Settings for the shell, the sandbox's network and rewind (2.1, 2.4, 2.5).
    /// `[sandbox] network`'s label and detail: off, on or the allowlist.
    NETWORK_LABEL = "Network for sandboxed commands";
    NETWORK_HELP = "Off: none. On: any address. Allowlist: only the domains chosen below, through LOW's proxy; a program that does not use the proxy cannot connect.";
    /// The tag of a choice that cannot be made here, in the terminal's list of choices.
    NOT_HERE = "not available here";
    /// Why Allow everything is not a choice for a project's default mode.
    ALLOW_ALL_DEFAULT_USER_ONLY = "Only your settings can make Allow everything the default mode.";
    /// The rows of the allowlist, `[shell]` and `[rewind]`.
    ALLOW_SETS_ROW = "Sites commands may reach";
    OTHER_DOMAINS_ROW = "Other domains";
    BACKGROUND_MAX_ROW = "Background commands at once";
    SHELL_WINDOWS_ROW = "Shell on Windows";
    SHELL_PATH_ROW = "Where the shell is";
    REWIND_COMMANDS_ROW = "Rewind covers commands";
    /// The groups of Settings › Advanced for `[shell]` and `[rewind]`.
    COMMANDS_GROUP = "Commands";
    REWIND_GROUP = "Rewind";
    /// `[rewind]`'s bounds: `{files}` `max_files` (`20,000`), `{secs}` `max_scan_ms` in
    /// seconds, `{mb}` `max_file_mb`.
    REWIND_BOUNDS = "Not tracked in a project with more than {files} files that are not ignored, or for a command whose scan takes over {secs} s. A file over {mb} MB is noted as changed but not kept. Set in config.toml's [rewind].";
    // The bell (2.6): Settings › General in the terminal.
    BELL_ROW = "Ring when a turn ends or waits";
}

// ---------------------------------------------------------------------------------------
// 4.4: the terminal's new words
// ---------------------------------------------------------------------------------------

words! { NEW:
    // The frame.
    SETTINGS = "Settings";
    MODEL_MANAGER = "Model manager";
    USAGE = "Usage";
    SCOPE_USER = "your settings";
    THIS_PROJECT = "this project";
    SCOPE_PROJECT = "this project: {name}";
    SCOPE_LOCAL = "this project, only you";
    WRITING_TO = "Writing to this project, only for you: {file}. Rows a project cannot hold are dimmed.";
    YOUR_SETTINGS_ONLY = "your settings only";
    NOT_SET_YOURS = "not set · yours: {value}";
    PROJECT_HOLDS = "A project's settings hold only the default model and effort, permissions, context, memory, the Claude fallback, MCP servers and hooks.";
    PROJECT_READ_ONLY = "The project's shared settings are read-only here: e opens .low/settings.toml in your editor.";
    SET_BY_PROJECT = "set by this project";
    UNTRUSTED = "LOW does not read this folder's settings until you trust it. Trust it in Projects.";
    NOT_A_PROJECT = "This folder is not a project.";
    CREATE_LOCAL = "Create .low/settings.local.toml in {name}?";
    CREATE_LOCAL_DETAIL = "It is this computer's own, not for committing.";
    TOO_SMALL = "Make the terminal larger for Settings (40 × 10 at least).";
    ESC_RETURNS = "Esc returns to the chat.";
    IN_THE_APP = "Settings are in the app: Ctrl+, opens them.";
    NOT_BUILT = "Not built yet.";
    // The inspector and the foot.
    VALUE = "Value";
    DEFAULT = "Default";
    RANGE = "Range";
    CHOICES = "Choices";
    STORED_IN = "Stored in";
    SET_BY = "Set by";
    YOURS = "Yours";
    APPLIES = "Applies";
    THE_DEFAULT = "the default";
    FROM_TO = "{n} to {m}";
    AND_UP = "{n} and up";
    CHANGED = "changed from the default";
    R_RESETS = "r resets it";
    I_MORE = "i more";
    ALREADY_DEFAULT = "Already the default";
    BACK_TO_DEFAULT = "{label}: back to {value} (the default)";
    NOT_AVAILABLE = "Not available: {reason}";
    FLAG_WINS = "started with {flag}, which wins for this run";
    VARIABLE_SET = "{variable} is set";
    PROJECT_WINS = "The project's value wins in this folder. Enter changes yours; s switches to this project's settings for you alone.";
    SAVED_YOURS_PROJECT_WINS = "Saved to your settings. This project's {value} still wins here.";
    // Problems.
    COULD_NOT_SAVE = "Could not save: {reason}. {label} is back at {value}.";
    WHOLE_NUMBER = "Type a whole number from {n} to {m}.";
    WHOLE_NUMBER_UP = "Type a whole number, {n} or more.";
    SECONDS = "Type a number of seconds, 0 or more.";
    NO_FILE_THERE = "No file there.";
    IS_FOLDER = "That is a folder.";
    NOT_PROGRAM = "That is not a program you can run.";
    NOT_FOLDER = "That is not a folder.";
    ADDRESS = "Type the server's address, starting with http:// or https://.";
    NOT_CHORD = "That is not a chord. Write the modifiers and a key: ctrl+shift+p.";
    PUT_PATH = "Put {path} where the file's path goes.";
    KEY_FROM_ENV = "This key comes from {VAR} in your environment.";
    UNTIL_IT_READS = "Nothing can be changed here until it reads.";
    DOES_NOT_PARSE = "{file} does not parse, so the defaults are shown: {error}.";
    NO_MATCH = "No setting matches \"{words}\".";
    FEWER_WORDS = "Try fewer words.";
    MATCHES = "{n} settings match \"{words}\"";
    ONE_MATCH = "1 setting matches \"{words}\"";
    TYPE_A_NAME = "Type a name.";
    // The session, from inside Settings.
    WAITING_APPROVAL = "The session is waiting for your approval: {title}";
    SESSION_ASKS = "The session asks: {question}";
    TURN_FINISHED = "The turn finished";
    TURN_FAILED = "The turn failed";
    ONE_SESSION = "This terminal shows one session. Resume it with the command.";
    THIS_SESSION = "This is the session in this terminal.";
    START_IT_WITH = "Start it with: low -m {model}";
    // Pages and groups.
    HOOKS = "Hooks";
    DESKTOP_APP = "Desktop app";
    THIS_TERMINAL = "This terminal";
    TOOLS = "Tools";
    USAGE_HISTORY = "Usage history";
    UPDATES = "Updates";
    REASONING = "Reasoning";
    MOTION = "Motion";
    WHERE_KEYS = "Where keys are kept";
    THIS_SESSION_GROUP = "This session";
    ALLOW_EVERYTHING = "Allow everything";
    LIMITS = "Limits";
    MEMORY_HERE = "Memory files in this folder";
    SUB_AGENTS = "Sub-agents";
    // "On this computer" (`agents.local_parallel`): sub-agents at once on a local model.
    AGENTS_HERE_OFF = "Off for local models";
    AGENTS_HERE_UNKNOWN = "Chosen when a local model is loaded";
    AGENTS_HERE_ONE = "One at a time on this computer";
    AGENTS_HERE_UP_TO = "Up to {n} at once with {model}";
    LOOK = "Look";
    REVIEW = "Review";
    DRAWING = "Drawing";
    LICENCE = "Licence";
    SHOW_FILTER = "Show";
    ALL = "All";
    OPEN_USAGE = "Open Usage";
    // Others.
    TERMINAL_INTERFACE = "The terminal interface";
    LOW_APP = "The LOW app";
    SYSTEM_KEYCHAIN = "The system keychain";
    PRIVATE_FILE = "A private file";
    NEVER = "Never";
    NO_LIMIT = "No limit";
    ONLY_WHEN_CLEANING = "Only when you clean up";
    BUILT_IN = "built in";
    YOURS_THEME = "yours";
    COLOURS_256 = "This terminal shows 256 colours, so the theme's colours are the nearest ones.";
    LET_SEARCH = "Let {provider} models search the web";
    CONFIRMED_IN = "Confirmed in {n} projects";
    CONFIRMED_IN_ONE = "Confirmed in 1 project";
    NOT_CONFIRMED = "Not confirmed in any project";
    NO_PROJECT_CONFIRMED = "No project is confirmed.";
    FORGET_CONFIRMATIONS = "Forget confirmations";
    FORGET_QUESTION = "Forget the confirmations?";
    FORGET_DETAIL = "Allow everything will ask again in every project.";
    REMOVE_KEY_QUESTION = "Remove the {provider} key?";
    REMOVE_KEY_DETAIL = "Its models leave the pickers until you add a key again.";
    REMOVE_SERVER_QUESTION = "Remove {server}?";
    REMOVE_SERVER_DETAIL = "Its section leaves config.toml, and its saved key goes too.";
    STORE_FILE_QUESTION = "Keep keys in a private file?";
    STORE_KEYCHAIN_QUESTION = "Keep keys in the system keychain?";
    KEYCHAIN_OFF = "LOW_KEYCHAIN=off is set: keys go to credentials.toml for this run.";
    STORE_DETAIL = "Keys and sign-ins saved in the keychain are not read any more. Add them again in Providers. LOW never moves them for you.";
    OPEN_ADDRESS = "If the page did not open, open this address on this computer:";
    COPY_ADDRESS = "Copy the address";
    COPIED_ADDRESS = "Copied the address";
    SIGN_IN_WAITS = "The sign-in waits ten minutes for the browser.";
    SELECT_WITH_MOUSE = "Select the address with the mouse: hold Shift (Option in iTerm2).";
    EVERY_TOOL = "every tool";
    EVERY_TURN = "every turn";
    HOOK_BEFORE = "Runs before the call's permission check. Exit code 2 blocks the call.";
    HOOK_AFTER = "Runs after the call. Exit code 2 adds what it printed to the result.";
    HOOK_STOP = "Runs when a turn ends.";
    HOOKS_INTRO = "Commands LOW runs before and after tool calls and when a turn ends.";
    HOOKS_EMPTY = "No hooks yet. Add one to config.toml, for example:";
    HOOKS_FOOT = "Add or change hooks in config.toml. See docs/hooks.md.";
    HOOK_BEFORE_GROUP = "Before a tool call";
    HOOK_AFTER_GROUP = "After a tool call";
    HOOK_STOP_GROUP = "When a turn ends";
    SKILLS_INTRO = "The model loads a skill when a task matches it.";
    OPEN_SKILLS_FOLDER = "Open the skills folder";
    TYPE_A_CHORD = "Type a chord";
    NO_COMMAND_KEY = "A terminal never sends Command, so this key works in the app only.";
    CHORD_MAY_NOT_ARRIVE = "Many terminals do not send this chord.";
    NOT_THERE = "not there";
    THIS_FOLDER = "this folder";
    FOLDER_MISSING = "the folder is missing";
    PINNED_NOTE = "Pinned projects come first in the app's sidebar.";
    VIEW = "View";
    SETUP_NOTE = "Asks the setup questions here, then comes back.";
    NO_SESSION = "No session is open here.";
    EGUI_ONLY = "The egui app only.";
    AUTOMATIC = "Automatic";
    USE_IT = "use it";
    HIDDEN_BY_YOURS = "Hidden by your server of the same name.";
    TRUST_FIRST = "Trust the project first.";
    TRUST_AGAIN = "The project's commands run once you trust it again (Projects).";
    DESKTOP_INTRO = "These apply in the LOW app, not in this terminal. They are kept in the same config.toml.";
    EDITOR_PLACEHOLDER = "the system's default";
    USE_IN_THIS_SESSION = "Use in this session";
    // Advanced.
    /// A name that is no tool a sub-agent can have.
    NOT_A_TOOL = "{name} is not a tool a sub-agent can have. The tools are: \
     {tools}.";
    /// credentials.toml's value: its path is never shown.
    NEVER_OPENED = "never opened from here";
    /// The inspector of config.toml.
    CONFIG_HELP = "LOW's settings file. Enter opens it in your editor \
     ($VISUAL, then $EDITOR, then vi); LOW reads it again when the editor closes, and says so \
     if it does not parse.";
    /// The inspector of the themes folder, Sessions and Logs.
    FOLDER_HELP = "Enter shows the folder in the file manager.";
    /// The inspector of the two diagnostics buttons.
    DIAGNOSTICS_HELP = "What low doctor prints, to read here or to copy.";
    // Appearance.
    /// The banner, and the reason every theme is dim, when `NO_COLOR` is set (2.12).
    NO_COLOR_IS_SET = "NO_COLOR is set: the mono theme is used.";
    /// The inspector of a theme.
    THEME_HELP = "The terminal and the app share the themes. Moving over a \
     theme previews it; Enter keeps it.";
    THEMES_NOTE = "Your own themes are files in the themes folder; a theme \
     that does not parse is listed with the reason and cannot be chosen.";
    PREVIEW = "Preview";
    THEME_KEY = "theme (wins over config.toml [ui] theme)";
    SHOW_THINKING_HELP = "Ctrl+T switches it in the chat.";
    REDUCE_MOTION_HELP = "No launch animation and a still working light, here and in the app.";
    // Hooks.
    /// The inspector's names for a hook's parts.
    MATCH = "Match";
    COMMAND = "Command";
    TIME_LIMIT = "Time limit";
    /// The tag of a project's hook the project's trust does not cover yet.
    NEEDS_TRUST = "Needs trust";
    /// The inspector's note on every hook.
    HOOKS_READ_ONLY = "Hooks are read-only here. e opens the file at this hook.";
    /// What the empty page offers to copy.
    HOOKS_EXAMPLE = "[[hooks.pre_tool_use]]\nmatch = \"bash(git push*)\"\ncommand = \"scripts/check-push.sh\"";
    // Local models.
    /// The help of "Memory kept free for the system" (3.4).
    HEADROOM_HELP = "Memory LOW leaves to the system and other applications when it fits a model.";
    /// The port's two choices.
    FIXED = "Fixed";
    // MCP servers.
    SERVERS_OF = "Servers of";
    YOUR_SERVERS_ONLY = "Your servers only";
    TOOLS_N = "Tools ({n})";
    TURN_ON_FIRST = "Turn it on, or trust the project, first";
    KEY_FOR = "Key for {server}";
    KEY_SENT_ONLY = "Kept in the keychain (or credentials.toml), and sent only to this server's address.";
    REFRESHING = "Refreshing tools…";
    // The model manager.
    ADD_A_MODEL = "Add a model…";
    EMPTY_NOTE = "Pick one from the catalog. LOW chooses the file that fits this computer.";
    LLAMA_MISSING = "llama.cpp was not found. Local models need it.";
    COPIED_INSTALL = "Copied the install command";
    COULD_NOT_LOOK = "Could not look at this computer: {error}";
    SEARCH_PLACEHOLDER = "Search, or paste a Hugging Face address";
    SEARCH_LABEL = "Search the catalog";
    FILTERS = "Filters";
    TOO_BIG_NOTE = "It needs more memory than this computer has.";
    HIDDEN = "{n} larger models are hidden: they need more memory than this computer has.";
    HIDDEN_ONE = "1 larger model is hidden: it needs more memory than this computer has.";
    NO_MATCH_NOTE = "Try other words, or fewer filters.";
    CLEAR_FILTERS = "Clear the filters";
    NO_ACTIVITY_NOTE = "Downloads, model loads and benchmarks appear here.";
    BENCH_OF = "Benchmark of {model}";
    MEASURING = "Measuring how fast it reads and writes";
    MEASURING_SHORT = "Measuring";
    BENCH_HELP = "Measure how fast this model reads and writes on this computer";
    UNMEASURED = "Benchmark measures them.";
    SPEEDS = "Speeds";
    MEMORY = "Memory";
    KV_CACHE = "KV cache";
    LOG_EMPTY = "Nothing in the log yet.";
    HAS_MODEL = "Has the model";
    WAITING = "Waiting";
    USES_IT = "Uses it";
    WORKING = "working it out";
    AT_SIZE = "At {ctx}: {verdict}";
    AUTOMATIC_NOT_SAVED = "Automatic is the size LOW picks. Choose a size to use it.";
    // Providers.
    SIGN_OUT_QUESTION = "Sign out of ChatGPT?";
    SIGN_OUT_DETAIL = "LOW asks OpenAI to end the sign-in, then forgets it on this computer.";
    NO_MODELS_LISTED = "No models listed yet";
    TEST_TO_LIST = "Test the key to list them";
    KEY_NEVER_SHOWN = "Tests run only when you ask. The key itself is never shown.";
    ADDRESS_HOLDS_NO_TOKEN = "The address is a page on this computer that forwards to OpenAI. It holds no token.";
    NO_MODELS_YET = "No models yet";
    SET_UP_FIRST = "Set up a model first";
    NOT_WORKING = "Not working · the test failed";
    OPENAI_COMPATIBLE = "OpenAI-compatible";
    SAVING = "Saving…";
    // Permissions.
    MODE = "Mode";
    MODE_HELP = "{mode} · Shift+Tab or /mode changes it.";
    REMOVE_RULES_QUESTION = "Remove the {n} rules of {list}?";
    PROJECT_RULE = "It is the project's rule, so it is read-only here. e \
     opens .low/settings.toml, where it is kept.";
    LOCAL_RULE = "It is this project's rule for you alone, so it is \
     read-only here. s switches to this project's settings for you, where x removes it.";
    RULES_ADD_UP = "Rules add up across your settings and a trusted project's.";
    ADD_A_RULE = "Add a rule…";
    // Projects.
    STORED_IN_STATE = "trust.toml and projects.toml, in LOW's state folder";
    COPY_PATH = "Copy the path";
    // Skills.
    /// The inspector's name for a skill's `SKILL.md`.
    FILE = "File";
    // Usage.
    LOADING = "◌ Loading";
    USAGE_EMPTY_NOTE = "The tokens and cost of every request appear here.";
    CHECK_PRICES = "Check for latest prices";
    CHECKING_PRICES = "Checking…";
    PROMPT_CACHING = "Prompt caching";
    ALL_PROJECTS = "All projects";
    ALL_MODELS = "All models";
    ALL_PROVIDERS = "All providers";
    ALL_KINDS = "All kinds";
    SORT_BY = "Sort by";
    LEGEND = "Legend";
    SAVE_TO = "Save to";
    PRICE_COPIED = "Copied the price row";
    LAST_SHOWN = "The last series shown cannot be hidden.";
    APPROXIMATE = "Approximate";
    // The screen's lists.
    /// After a write that failed: Enter on the banner takes it away.
    DISMISS = "Enter dismisses";
    // The keys' box.
    /// The title of the keys' box.
    KEYS_TITLE = "Keys in Settings";
    /// What any key does in a box of text.
    ANY_KEY = "any key closes";
    // The screen's status line.
    /// The status line's words while `low doctor`'s report is made.
    DIAGNOSING = "Making the diagnostics…";
    /// After the session's question on the status line.
    ESC_CHAT = "Esc returns to the chat";
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The host and the views say the same: `low_types` makes the sidebar's words.
    #[test]
    fn the_working_words_are_low_types_own() {
        assert_eq!(AGENTS_WORKING_ONE, low_types::AGENTS_WORKING_ONE);
        assert_eq!(AGENTS_WORKING_MANY, low_types::AGENTS_WORKING_MANY);
    }

    /// The rewind dialog's line, filled as the engine's notes say it
    /// (`low_types::Event::RewindPreview`).
    #[test]
    fn the_rewind_lines_fill_to_the_plans_words() {
        let line = fill(
            REWIND_ALSO_UNDOES,
            &[
                ("commands", &fill(COMMANDS_N, &[("n", "2")])),
                ("files", &fill(FILES_N, &[("n", "5")])),
            ],
        );
        assert_eq!(line, "Also undoes what 2 commands changed (5 files).");
        assert_eq!(
            fill(
                PROC_RUNNING,
                &[("time", "3:12"), ("lines", &fill(LINES_N, &[("n", "42")]))]
            ),
            "running · 3:12 · 42 lines"
        );
    }

    #[test]
    fn templates_fill_and_names_are_unique() {
        assert_eq!(fill(TRUST, &[("name", "api")]), "Trust api?");
        let mut names: Vec<&str> = SHARED.iter().chain(NEW).map(|(n, _)| *n).collect();
        let all = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all);
    }
}
