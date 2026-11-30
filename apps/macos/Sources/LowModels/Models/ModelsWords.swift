/// The fixed words of the model manager and the sidebar foot (ui-spec 6.5, 6.1.1, 6.11,
/// 6.12), in one place for the views, their accessibility and the tests.
public enum ModelsWords {
    // The page.
    public static let title = "Local models"
    /// The view switch. 8.3 names no such control; the mockup labels it so.
    public static let viewSwitch = "Local models view"

    // The machine card.
    public static let thisComputer = "This computer"
    public static let lookingAtComputer = "Looking at this computer"
    public static let checkAgain = "Check again"
    /// The words of 6.11 for llama.cpp missing.
    public static let serverMissing = "llama.cpp was not found. Local models need it."
    public static let locate = "Locate…"

    // The end of the Library (6.5, plan-frontier 5.4).
    /// The last tile of the cards: it opens "Add a model".
    public static let addModel = "Add a model"
    /// The dialog's file chooser button.
    public static let chooseFile = "Choose a .gguf file…"
    /// The heading of the providers under the cards.
    public static let cloud = "Cloud"
    public static let addFromHuggingFace = "Add from Hugging Face…"
    public static let addFile = "Add a .gguf file…"
    /// The dialog of "Add from Hugging Face…": its title, its field and its main button.
    public static let lookUpTitle = "Add a model"
    public static let lookUpField = "Repository or file address"
    public static let lookUp = "Look up"
    public static let readingFiles = "Reading the file list"
    public static let recommended = "Recommended"
    /// The file table's button: "Download 6.0 GB".
    public static func downloadSize(_ bytes: Int64) -> String {
        "Download \(ModelsFormat.bytes(Int(bytes)))"
    }

    // Model cards.
    public static let running = "Running"
    public static let loading = "Loading"
    public static let couldNotLoad = "Could not load"
    public static let defaultChip = "Default"
    /// Running: a running model's last log lines, and the file they are from.
    public static let serverLog = "Server log"
    public static let openLogFile = "Open the log file"
    public static let onDisk = "on disk"
    /// A Benchmark that failed without saying why.
    public static let benchmarkFailed = "The model could not be measured."
    /// The warning on a stopped model's card in low-memory mode (10.3, 12.7): what its
    /// plan leaves of this computer's memory, in whole MB.
    public static func leavesLittle(_ mb: Int) -> String {
        "This model leaves \(max(0, mb)) MB for everything else. LOW and other applications "
            + "may become slow."
    }

    // The detail panel.
    public static let closeDetail = "Close details"
    /// The panel's group: "Details of bonsai-2.5-27b".
    public static func details(of id: String) -> String { "Details of \(id)" }
    public static let contextSize = "Context size"
    public static let kvCache = "KV cache"
    public static let sessionsUsing = "Sessions using this model"
    public static let speeds = "Speeds"
    public static let reading = "Reading"
    public static let writing = "Writing"
    public static let notMeasured = "Benchmark measures them."
    public static let planning = "Planning"
    /// The panel's line under the bar of a plan: "Fits at 64K context with an f16 KV cache".
    public static func planLine(_ verdict: String, ctx: Int, kv: String) -> String {
        "\(verdict) at \(ModelsFormat.context(ctx)) context with a \(kv) KV cache"
    }

    // The catalog.
    public static let searchCatalog = "Search the catalog"
    public static let searchPlaceholder = "Search, or paste a Hugging Face address"
    /// The button under the search field when it holds a Hugging Face address
    /// (`low_view::app::LOOK_UP_HF`).
    public static let lookUpOnHuggingFace = "Look up on Hugging Face"
    public static let filters = "Filters"
    public static let noMatches = "No model in the catalog matches."
    public static let run = "Run"
    public static let download = "Download"
    public static let installed = "Installed"
    public static let downloading = "Downloading"
    public static let from = "from"
    public static let show = "Show"
    /// Why a model that is too big cannot be downloaded: the folded row's words.
    public static let tooBigReason = "It needs more memory than this computer has."

    // Activity.
    public static let measuring = "Measuring"
    public static let measured = "Measured"
    /// A Benchmark row: "Benchmark granite-4.2-3b".
    public static func benchmark(_ model: String) -> String { "Benchmark \(model)" }
    public static let starting = "Starting"
    public static let checkingSHA = "Checking SHA-256"
    public static let downloadFailed = "The download failed"
    public static let partKept = "The part already downloaded is kept."
    public static let clearFinished = "Clear finished"

    // Empty states (6.12).
    public static let noModels = "No local models yet"
    public static let noModelsText =
        "Pick one from the catalog. LOW chooses the file that fits this computer."
    public static let browseCatalog = "Browse the catalog"
    /// Activity with nothing in it, as the egui page says it.
    public static let noActivity = "No activity yet"
    public static let noActivityText = "Downloads, model loads and benchmarks appear here."
    public static let noneRunning = "No model is running"
    public static let noneRunningText = "A local model starts when a session needs it."
    public static let showInstalled = "Show installed models"

    /// "Files are kept in ~/.local/share/low/models."
    public static func filesKept(in folder: String) -> String {
        "Files are kept in \(folder)."
    }

    /// The folded row of the catalog: "5 larger models are hidden: they need more memory
    /// than this computer has."
    public static func hidden(_ count: Int) -> String {
        count == 1
            ? "1 larger model is hidden: it needs more memory than this computer has."
            : "\(count) larger models are hidden: they need more memory than this computer has."
    }
}
