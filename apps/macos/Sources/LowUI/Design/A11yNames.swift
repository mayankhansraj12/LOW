/// The accessible names of ui-spec 8.3. Tests on both platforms look elements up by them,
/// so they are fixed: `all` holds exactly the lines of `tests/fixtures/ui/a11y-names.txt`,
/// in its order. A name with a part that varies is a template in braces (`{name}, project`)
/// with a function that fills it in.
public enum A11y {
    /// New session button.
    public static let newSession = "New session"
    /// Sidebar search.
    public static let searchSessions = "Search sessions"
    /// Sidebar filter button, which opens its menu.
    public static let filterSessions = "Filter sessions"
    /// Sidebar list.
    public static let sessions = "Sessions"
    /// Project row.
    public static let projectTemplate = "{name}, project"
    /// Session row.
    public static let sessionTemplate = "{title}"
    /// Local model row.
    public static let localModelTemplate = "Local model {name}"
    /// Stop a local model's server: the sidebar foot's model row, the inspector's Model tab.
    public static let stopModel = "Stop model"
    /// Navigation row to the model manager.
    public static let localModels = "Local models"
    /// Navigation row to the Usage screen, and the screen.
    public static let usage = "Usage"
    /// Navigation row to settings.
    public static let settings = "Settings"
    /// Sidebar toggle.
    public static let sidebar = "Sidebar"
    /// Inspector toggle, and the inspector's tab list.
    public static let inspector = "Inspector"
    /// The grip on the sidebar's line.
    public static let resizeSidebar = "Resize sidebar"
    /// The grip on the inspector's line.
    public static let resizeInspector = "Resize inspector"
    /// View switch.
    public static let view = "View"
    /// View switch: the rich view.
    public static let rich = "Rich"
    /// View switch: the terminal view.
    public static let terminal = "Terminal"
    /// Review chip, and the inspector's Review tab (was "Changes", D18).
    public static let review = "Review"
    /// More.
    public static let moreActions = "More actions"
    /// Transcript.
    public static let conversation = "Conversation"
    /// User message.
    public static let you = "You"
    /// Assistant message.
    public static let low = "LOW"
    /// The sidebar's brand row (a status): its value is the light in words
    /// (`BrandLight.words`).
    public static let brand = low
    /// Reasoning row.
    public static let reasoning = "Reasoning"
    /// Tool row.
    public static let toolTemplate = "{verb} {argument}"
    /// Group row.
    public static let explored = "Explored"
    /// Approval card.
    public static let approvalCardTemplate = "Approval needed: {title}"
    /// Approval card button.
    public static let allowOnce = "Allow once"
    /// An approval card's session button, whatever its default scope (5.21); the items of
    /// its menu are named by their labels.
    public static let allowForSession = "Allow for this session"
    /// Approval card button.
    public static let deny = "Deny"
    /// Approval card button.
    public static let stopTurn = "Stop turn"
    /// Question card.
    public static let questionCardTemplate = "LOW asks: {question}"
    /// Question card option.
    public static let optionTemplate = "{n}: {option}"
    /// Composer text.
    public static let message = "Message"
    /// Composer control: the add menu.
    public static let add = "Add"
    /// Composer control: the mode picker.
    public static let permissionMode = "Permission mode"
    /// Composer control: the model picker, and the inspector's Model tab.
    public static let model = "Model"
    /// Composer control: the effort picker.
    public static let reasoningEffort = "Reasoning effort"
    /// The mode menu's last item and the confirmation dialog's button (6.15).
    public static let allowEverything = "Allow everything"
    /// The header chip while the mode is on: a click returns to Ask.
    public static let stopAllowingEverything = "Stop allowing everything"
    /// Send.
    public static let send = "Send"
    /// Stop.
    public static let stop = "Stop"
    /// A queued message's button that takes it back before it is sent.
    public static let takeBack = "Take back"
    /// Plan strip, and the inspector's Plan tab.
    public static let plan = "Plan"
    /// Chat status line, toast and banner: their own text.
    public static let textTemplate = "{its text}"
    /// Context meter, and the inspector's Context tab.
    public static let context = "Context"
    /// "Jump to latest" pill.
    public static let jumpToLatest = "Jump to latest"
    /// "Jump to latest" pill while an approval waits below.
    public static let approvalNeeded = "Approval needed"
    /// "Jump to latest" pill while a question waits below.
    public static let questionWaiting = "Question waiting"
    /// File row.
    public static let pathTemplate = "{path}"
    /// Revert button.
    public static let revertThisFile = "Revert this file"
    /// Revert button.
    public static let revertAll = "Revert all"
    /// Diff view.
    public static let diffTemplate = "Diff of {path}"
    /// To-do item.
    public static let todoTemplate = "{text}"
    /// Memory-fit bar.
    public static let memory = "Memory"
    /// Progress bar.
    public static let progressTemplate = "{what it measures}"
    /// Spinner.
    public static let working = "Working"
    /// Fit chip.
    public static let fits = "Fits"
    /// Fit chip.
    public static let tight = "Tight"
    /// Fit chip.
    public static let tooBig = "Too big"
    /// Command palette.
    public static let commandPalette = "Command palette"
    /// Command palette input.
    public static let search = "Search"
    /// Command palette list.
    public static let results = "Results"
    /// Terminal grid.
    public static let terminalView = "Terminal view"
    /// Settings' first navigation row in the egui app; the Mac app has a Settings window.
    public static let backToSessions = "Back to sessions"
    /// Settings navigation: the sections ("Local models" and "Context" are named above).
    public static let general = "General"
    public static let appearance = "Appearance"
    public static let providers = "Providers"
    public static let permissions = "Permissions"
    public static let mcpServers = "MCP servers"
    public static let keybindings = "Keybindings"
    public static let projects = "Projects"
    public static let advanced = "Advanced"
    public static let about = "About"
    /// Settings search.
    public static let searchSettings = "Search settings"
    /// Settings › Permissions: forget the Allow everything confirmations.
    public static let forgetConfirmations = "Forget confirmations"
    /// Onboarding stepper.
    public static let stepperTemplate = "Step {n} of 3"
    /// Model manager view switch.
    public static let localModelsView = "Local models view"
    /// Model manager view switch: its radios.
    public static let library = "Library"
    public static let discover = "Discover"
    public static let activity = "Activity"
    /// Machine card.
    public static let thisComputer = "This computer"
    /// Model card.
    public static let modelCardTemplate = "{model id}"
    /// Provider row.
    public static let providerTemplate = "{provider}"
    /// The ChatGPT offer card.
    public static let useYourChatGPTPlan = "Use your ChatGPT plan"
    /// Send, while the composer holds a `# ` note.
    public static let remember = "Remember"

    // The general harness (plan-finish F5).
    /// A queued row's button that steers the running turn with it.
    public static let sendNow = "Send now"
    /// A block's handle in the gutter.
    public static let copyReferenceTemplate = "Copy reference {handle}"
    /// A block's menu items: copy its handle, quote it in the composer.
    public static let copyReference = "Copy reference"
    public static let quoteInReply = "Quote in reply"
    /// A reference chip in prose.
    public static let referenceTemplate = "{target}, reference"
    /// The transcript's and the sidebar's menu items.
    public static let forkFromHere = "Fork from here"
    public static let fork = "Fork"
    /// The load sequence.
    public static let loadingTemplate = "Loading {model}"

    // The Review and Plan tabs and the Usage page (frontier S3).
    /// The hunk bar's Revert.
    public static let revertHunk = "Revert hunk"
    /// The file header's revert for a file the session created.
    public static let deleteThisFile = "Delete this file"
    /// The summary's kept count, which goes to the next hunk not kept.
    public static let nextHunkToReview = "Next hunk to review"
    public static let keepAll = "Keep all"
    public static let keepFile = "Keep file"
    /// The hunk bar's Keep (A); pressed when kept.
    public static let keepHunk = "Keep hunk"
    /// The file header's path, which opens the file at the line.
    public static let openPathTemplate = "Open {path}"
    /// The file header's counts, which filter to added or removed lines.
    public static let addedLines = "Added lines"
    public static let removedLines = "Removed lines"
    /// A hunk (a group).
    public static let hunkTemplate = "Hunk at line {n}"
    /// A line's comment button: the gutter's (+), C.
    public static let commentOnLineTemplate = "Comment on line {n}"
    /// The comment field, and its buttons.
    public static let comment = "Comment"
    public static let saveComment = "Save comment"
    public static let discardComment = "Discard comment"
    /// Sends the drafts as one message; its value is the count.
    public static let sendComments = "Send comments to LOW"
    /// The tab bar's toggle that gives Review the chat area's width.
    public static let reviewMode = "Review mode"
    // The design pass's Review (ui-spec.md 6.1.5 and 8.3).
    /// The summary bar's view menu, and its items.
    public static let reviewOptions = "Review options"
    public static let wrapLongLines = "Wrap long lines"
    public static let trimSharedIndentation = "Trim shared indentation"
    public static let foldKeptHunks = "Fold kept hunks"
    public static let expandAll = "Expand all"
    public static let goToTheFileList = "Go to the file list"
    public static let keyboardShortcuts = "Keyboard shortcuts"
    /// The file menu's radio group of lines: all, or only the added or removed ones.
    public static let allLines = "All lines"
    /// The file index (a list).
    public static let files = "Files"
    /// A file header's menu.
    public static let fileActions = "File actions"
    /// The file header's revert for a file the session deleted.
    public static let restoreThisFile = "Restore this file"
    /// A saved comment's buttons.
    public static let editComment = "Edit comment"
    public static let deleteComment = "Delete comment"
    /// The send bar's popover of drafts.
    public static let drafts = "Drafts"
    /// Review mode's way back.
    public static let backToChat = "Back to chat"
    /// Review mode's layout control (a radio group) and its radios.
    public static let diffLayout = "Diff layout"
    public static let unified = "Unified"
    public static let split = "Split"
    /// A to-do row's hover menu in the Plan tab.
    public static let stepActions = "Step actions"
    /// "+ Add a step…", and the field it opens.
    public static let addAStep = "Add a step"
    public static let step = "Step"
    /// The Plan tab's foot.
    public static let revisePlan = "Ask LOW to revise the plan"
    /// The Usage tiles (buttons that set the chart's metric).
    public static let spend = "Spend"
    public static let tokens = "Tokens"
    public static let cache = "Cache"
    public static let speed = "Speed"
    public static let work = "Work"
    /// The chart's metric (a radio group) and its radios; Tokens and Cache are named above.
    public static let chart = "Chart"
    public static let cost = "Cost"
    public static let requests = "Requests"
    /// The chart's stacking (a radio group) and its radios; Model is named above.
    public static let stackBy = "Stack by"
    public static let stackNone = "None"
    public static let stackProject = "Project"
    public static let stackKind = "Kind"
    /// The chart's legend (a list) and its series (toggle buttons).
    public static let legend = "Legend"
    public static let seriesTemplate = "{series}"
    /// Where it went (a list) and its bars (buttons).
    public static let whereItWent = "Where it went"
    public static let labelTemplate = "{label}"
    /// The calendar of days (an image, one focus stop).
    public static let whenYouWork = "When you work"
    /// The Cache health card (a group).
    public static let cacheHealth = "Cache health"
    /// A session's waterfall (an image).
    public static let requestsOfThisSession = "Requests of this session"

    // The finish round's names (plan-finish C0).
    /// A block's menu item: a link to the block (`low://session/<id>#6.3`).
    public static let copyLink = "Copy link"
    /// An answer's menu item and its line's button.
    public static let copyReply = TranscriptA11y.copyReply
    /// A tool call's menu item.
    public static let copyOutput = TranscriptA11y.copyOutput
    /// The Context tab's menu.
    public static let moreContextActions = "More context actions"
    /// The Review tab's changes pill: "1 file changed · Show", "3 files changed · Show".
    public static let filesChangedTemplate = "{files} changed \u{00b7} Show"
    /// The Library's last tile.
    public static let addAModel = "Add a model"
    /// The sidebar foot's transfers row, and its tray.
    public static let downloads = "Downloads"
    /// The model detail panel's close.
    public static let closeDetails = "Close details"
    /// The model detail panel's context sizes (a radio group).
    public static let contextSize = "Context size"
    /// A settings row's info button, and its popover.
    public static let aboutRowTemplate = "About {label}"
    /// The Providers page's add tiles (a group).
    public static let addAProvider = "Add a provider"
    /// A Discover model's look-up of its files.
    public static let lookUpOnHuggingFace = "Look up on Hugging Face"
    /// "Add a model from Hugging Face": Discover's button that opens it, the dialog, and its
    /// address field (`low_view::words`' ADD_FROM_HF, HF_TITLE, HF_FIELD).
    public static let addFromHuggingFace = "Add from Hugging Face…"
    public static let hfDialog = "Add a model from Hugging Face"
    public static let hfField = "Hugging Face address"
    /// A web search's row in a step (a disclosure): "Web search: rust 2027 edition".
    public static let webSearchTemplate = "Web search: {query}"
    /// One of a search's results (a link): "Announcing Rust 2027, blog.rust-lang.org".
    public static let webResultTemplate = "{title}, {domain}"
    /// The row of pages an answer cited (a group).
    public static let sources = "Sources"
    /// One of an answer's sources (a link): "Source lwn.net".
    public static let sourceTemplate = "Source {domain}"

    // Attached files (plan-attachments 7.14; ui-spec 5.26, 6.16).
    /// The add menu's first item.
    public static let attachFiles = "Attach files"
    /// The tray, and a message's files (a group).
    public static let attachments = "Attachments"
    /// A file's tile, a sent file's card: "report.pdf, attachment".
    public static let fileTileTemplate = "{file name}, attachment"
    /// A sent image in the gallery: "screenshot.png, image".
    public static let fileImageTemplate = "{file name}, image"
    /// A tile's close: "Remove report.pdf".
    public static let removeFileTemplate = "Remove {file name}"
    /// The gallery's "+2" tile: "Show 2 more images".
    public static let moreImagesTemplate = "Show {n} more images"
    /// The cards' "Show 3 more files".
    public static let moreFilesTemplate = "Show {n} more files"
    /// A choice row (a group): "manual.pdf needs a choice".
    public static let needsAChoiceTemplate = "{file name} needs a choice"
    /// The egui preview sheet (a dialog); listed for parity.
    public static let previewOfTemplate = "Preview of {file name}"
    /// The preview sheet's buttons.
    public static let previous = "Previous"
    public static let next = "Next"
    public static let openInTheDefaultApp = "Open in the default app"
    public static let closePreview = "Close preview"
    /// The Context tab's files (a list), and each row: its file's name.
    public static let filesInContext = "Files in context"
    public static let fileRowTemplate = "{file name}"
    /// A file reference's popover (a dialog): "report.pdf, page 3".
    public static let filePageTemplate = "{file name}, page {n}"
    /// Sub-agents (ui-spec 5.27, 6.1.6): the header's chip, and the Agents tab's tree.
    public static let subAgents = "Sub-agents"
    /// The inspector's Agents tab and its panel.
    public static let agents = "Agents"
    /// A sub-agent's row in the tree, its line in the transcript: "Sub-agent: Find the
    /// parser".
    public static let subAgentTemplate = "Sub-agent: {task}"
    /// A batch's step in the transcript: "3 sub-agents".
    public static let nSubAgentsTemplate = "{n} sub-agents"
    /// A turn's row in the tree: "Turn 6".
    public static let turnTemplate = "Turn {n}"
    /// The Agents tab's foot, a sub-agent row's menu.
    public static let stopThisSubAgent = "Stop this sub-agent"
    public static let showInChat = "Show in chat"
    public static let showInAgents = "Show in Agents"
    public static let openLog = "Open log"
    /// The approval card's queue badge.
    public static let nextRequest = "Next request"
    /// What opens the sub-agent sheet (ui-spec 6.18): the Agents tab's foot, a sub-agent
    /// line's menu, the report card's foot.
    public static let openTranscript = "Open transcript"
    /// The sub-agent sheet's transcript (a list); the sheet is a dialog named
    /// `subAgentTemplate`.
    public static let subAgentConversation = "Sub-agent conversation"
    /// The sub-agent sheet's head: the turn's previous and next sub-agent, and its close.
    public static let previousSubAgent = "Previous sub-agent"
    public static let nextSubAgent = "Next sub-agent"
    public static let closeSubAgentTranscript = "Close sub-agent transcript"

    /// Every name, in the order of the fixture.
    public static let all: [String] = [
        newSession, searchSessions, filterSessions, sessions, projectTemplate, sessionTemplate,
        localModelTemplate, stopModel, localModels, usage, settings, sidebar, inspector,
        resizeSidebar, resizeInspector, view, rich, terminal, review, moreActions, conversation,
        you, low, reasoning, toolTemplate, explored, approvalCardTemplate, allowOnce,
        allowForSession, deny, stopTurn, questionCardTemplate, optionTemplate,
        message, add, permissionMode, model, reasoningEffort, allowEverything,
        stopAllowingEverything, send, stop, takeBack, plan, textTemplate, context, jumpToLatest,
        approvalNeeded, questionWaiting, nextHunkToReview, reviewOptions, keepAll, revertAll,
        wrapLongLines, trimSharedIndentation, foldKeptHunks, expandAll, goToTheFileList,
        reviewMode, keyboardShortcuts, allLines, addedLines, removedLines, files, pathTemplate,
        openPathTemplate, fileActions, keepFile, keepHunk, revertThisFile, revertHunk,
        deleteThisFile, restoreThisFile, hunkTemplate, diffTemplate, commentOnLineTemplate,
        comment, saveComment, discardComment, editComment, deleteComment, sendComments, drafts,
        backToChat, diffLayout, unified, split, todoTemplate, stepActions, addAStep,
        step, revisePlan, memory, progressTemplate, working, fits, tight, tooBig, commandPalette,
        search, results, terminalView, backToSessions, general, appearance, providers, permissions,
        mcpServers, keybindings, projects, advanced, about, searchSettings, forgetConfirmations,
        stepperTemplate, localModelsView, library, discover, activity, thisComputer,
        modelCardTemplate, providerTemplate, useYourChatGPTPlan, remember, sendNow,
        copyReferenceTemplate, copyReference, quoteInReply, referenceTemplate,
        forkFromHere, fork,
        loadingTemplate, spend, tokens, cache,
        speed, work, chart, cost, requests, stackBy, stackNone, stackProject, stackKind, legend,
        seriesTemplate, whereItWent, labelTemplate, whenYouWork, cacheHealth, requestsOfThisSession,
        copyLink, copyReply, copyOutput, moreContextActions, filesChangedTemplate,
        addAModel, downloads, closeDetails, contextSize, aboutRowTemplate, addAProvider,
        lookUpOnHuggingFace, addFromHuggingFace, hfDialog, hfField, webSearchTemplate,
        webResultTemplate, sources, sourceTemplate,
        attachFiles, attachments, fileTileTemplate, fileImageTemplate, removeFileTemplate,
        moreImagesTemplate, moreFilesTemplate, needsAChoiceTemplate, previewOfTemplate, previous,
        next, openInTheDefaultApp, closePreview, filesInContext, fileRowTemplate,
        filePageTemplate, subAgents, agents, subAgentTemplate, nSubAgentsTemplate, turnTemplate,
        stopThisSubAgent, showInChat, showInAgents, openLog, nextRequest, openTranscript,
        subAgentConversation, previousSubAgent, nextSubAgent, closeSubAgentTranscript,
    ]

    /// A project row: "api-server, project".
    public static func project(_ name: String) -> String {
        fill(projectTemplate, ["name": name])
    }

    /// A session row: its title.
    public static func session(_ title: String) -> String {
        fill(sessionTemplate, ["title": title])
    }

    /// The local model row: "Local model bonsai-2.5-27b".
    public static func localModel(_ name: String) -> String {
        fill(localModelTemplate, ["name": name])
    }

    /// A tool row: "read tests/parser.rs:1-150".
    public static func tool(_ verb: String, _ argument: String) -> String {
        fill(toolTemplate, ["verb": verb, "argument": argument])
    }

    /// An approval card: "Approval needed: edit tests/parser.rs".
    public static func approvalCard(_ title: String) -> String {
        fill(approvalCardTemplate, ["title": title])
    }

    /// A question card: "LOW asks: Which test runner?".
    public static func questionCard(_ question: String) -> String {
        fill(questionCardTemplate, ["question": question])
    }

    /// An option of a question card: "1: cargo test".
    public static func option(_ n: Int, _ option: String) -> String {
        fill(optionTemplate, ["n": String(n), "option": option])
    }

    /// The chat status line, a toast or a banner: its own text.
    public static func text(_ text: String) -> String {
        fill(textTemplate, ["its text": text])
    }

    /// A file row: its path.
    public static func path(_ path: String) -> String {
        fill(pathTemplate, ["path": path])
    }

    /// A diff view: "Diff of src/lexer.rs".
    public static func diff(_ path: String) -> String {
        fill(diffTemplate, ["path": path])
    }

    /// A file header's path button: "Open src/lexer.rs".
    public static func openPath(_ path: String) -> String {
        fill(openPathTemplate, ["path": path])
    }

    /// A hunk: "Hunk at line 41".
    public static func hunk(_ line: Int) -> String {
        fill(hunkTemplate, ["n": String(line)])
    }

    /// A line's comment button: "Comment on line 43".
    public static func commentOnLine(_ line: Int) -> String {
        fill(commentOnLineTemplate, ["n": String(line)])
    }

    /// A to-do item: its text.
    public static func todo(_ text: String) -> String {
        fill(todoTemplate, ["text": text])
    }

    /// A progress bar: what it measures ("Downloading granite-4.2-8b").
    public static func progress(_ what: String) -> String {
        fill(progressTemplate, ["what it measures": what])
    }

    /// The onboarding stepper: "Step 2 of 3".
    public static func stepper(_ n: Int) -> String {
        fill(stepperTemplate, ["n": String(n)])
    }

    /// A model card: the model's id.
    public static func modelCard(_ id: String) -> String {
        fill(modelCardTemplate, ["model id": id])
    }

    /// A provider row: its provider's name ("Anthropic").
    public static func provider(_ name: String) -> String {
        fill(providerTemplate, ["provider": name])
    }

    /// The Review tab's changes pill: "1 file changed · Show".
    public static func filesChanged(_ files: Int) -> String {
        fill(filesChangedTemplate, ["files": "\(files) \(files == 1 ? "file" : "files")"])
    }

    /// A settings row's info button: "About Theme".
    public static func aboutRow(_ label: String) -> String {
        fill(aboutRowTemplate, ["label": label])
    }

    /// A web search's row: "Web search: rust 2027 edition".
    public static func webSearch(_ query: String) -> String {
        fill(webSearchTemplate, ["query": query])
    }

    /// A search result's link: "Announcing Rust 2027, blog.rust-lang.org".
    public static func webResult(_ title: String, domain: String) -> String {
        fill(webResultTemplate, ["title": title, "domain": domain])
    }

    /// A file's tile or card: "report.pdf, attachment".
    public static func fileTile(_ name: String) -> String {
        fill(fileTileTemplate, ["file name": name])
    }

    /// A sent image in the gallery: "screenshot.png, image".
    public static func fileImage(_ name: String) -> String {
        fill(fileImageTemplate, ["file name": name])
    }

    /// A tile's close: "Remove report.pdf".
    public static func removeFile(_ name: String) -> String {
        fill(removeFileTemplate, ["file name": name])
    }

    /// A choice row: "manual.pdf needs a choice".
    public static func needsAChoice(_ name: String) -> String {
        fill(needsAChoiceTemplate, ["file name": name])
    }

    /// A source's link under an answer: "Source lwn.net".
    public static func source(_ domain: String) -> String {
        fill(sourceTemplate, ["domain": domain])
    }

    /// Replaces each `{part}` of a template with its value; other text stays.
    public static func fill(_ template: String, _ values: [String: String]) -> String {
        var out = ""
        var rest = Substring(template)
        while let open = rest.firstIndex(of: "{"),
            let close = rest[open...].firstIndex(of: "}")
        {
            out += rest[..<open]
            let key = String(rest[rest.index(after: open)..<close])
            out += values[key] ?? String(rest[open...close])
            rest = rest[rest.index(after: close)...]
        }
        return out + rest
    }
}
