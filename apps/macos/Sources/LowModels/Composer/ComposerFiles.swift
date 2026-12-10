import Foundation
import LowProtocol

// Attached files in the composer (plan-attachments 7.2 to 7.7, ui-spec 5.26): the tray of
// files that go with the next message. A file crosses to the host as a path
// (`attach.stage`), which copies and reads it and answers its blob, or the sentence that
// says why LOW does not take it; `attach.plan` then says how each file goes to the
// session's model and what the tray costs. The host writes every word of a file (`facts`,
// `note`, an offer's `label`, the total's `line`); the composer only says what is between:
// reading, dropping, too many.

/// One file of the tray, from the moment it is added: its tile shows at once and fills in.
public struct TrayFile: Hashable, Sendable, Identifiable {
    /// The app's own number for it (`StageFile.token`), unique in the app.
    public var id: Int
    /// The name the tile shows: the file's own, or "Pasted image".
    public var name: String
    /// Where it came from on this computer, for "Show in the file manager" and the tile's
    /// picture; `nil` for a paste.
    public var origin: String?
    /// The text of a long paste, for "Insert as text instead".
    public var pastedText: String?
    /// What `attach.stage` answered; `nil` while it reads.
    public var staged: StagedFile?
    /// The form chosen; `auto` until a choice.
    public var send: FileSend?
    /// How it goes to the model now; `nil` until `attach.plan` answered.
    public var plan: FilePlan?
    /// How far reading it has got (`attach.progress`).
    public var progress: AttachProgress?
    /// Reading it took longer than `stage_quiet_ms`: the tile says so.
    public var slow = false

    public init(
        id: Int, name: String, origin: String? = nil, pastedText: String? = nil,
        staged: StagedFile? = nil, send: FileSend? = nil, plan: FilePlan? = nil
    ) {
        self.id = id
        self.name = name
        self.origin = origin
        self.pastedText = pastedText
        self.staged = staged
        self.send = send
        self.plan = plan
    }

    /// Its kind: the host's, else a guess from the name.
    public var kind: AttachKind { staged?.kind ?? ComposerFiles.kind(of: origin ?? name) }

    /// The tile's state.
    public var state: TrayFileState {
        guard staged != nil, let plan else {
            guard slow else { return .quiet }
            if let p = progress, let done = p.done, let total = p.total, total > 0 {
                return .reading(Double(done) / Double(total))
            }
            return .reading(nil)
        }
        switch plan.level {
        case .warn: return .choice
        case .error: return .refused
        default: return .ready
        }
    }

    /// The line under the name: the facts, the short reason, or how far reading has got.
    public var line: String {
        switch state {
        case .quiet: ""
        case .reading: ComposerFiles.readingFacts(progress)
        case .choice, .refused: plan?.short ?? plan?.facts ?? ""
        case .ready: plan?.facts ?? ""
        }
    }

    /// The tile's tooltip: why the file goes in another form, else its name.
    public var tooltip: String {
        if let note = plan?.note, !note.isEmpty { return note }
        return name
    }

    /// It holds Send: it is being read, or it waits for a choice.
    public var holds: Bool {
        switch state {
        case .quiet, .reading, .choice, .refused: true
        case .ready: false
        }
    }

    /// Its choice row, while it waits for one.
    public var choice: ChoiceRow? {
        guard let plan, plan.level == .warn || plan.level == .error else { return nil }
        return ChoiceRow(
            file: id, name: name, sentence: plan.note ?? plan.short ?? plan.facts,
            blocked: plan.level == .error || !plan.offers.contains { $0.send != nil },
            offers: Array(plan.offers.prefix(ComposerFiles.offersPerRow)))
    }
}

/// What a tile shows (ui-spec 5.26).
public enum TrayFileState: Hashable, Sendable {
    /// Just added and not read yet, for less than `stage_quiet_ms`: the name alone.
    case quiet
    /// Being read; the share done where a count exists.
    case reading(Double?)
    case ready
    /// It waits for a choice.
    case choice
    /// It cannot go as it is.
    case refused
}

/// The row between the tray and the text for a file that waits for a choice (plan 7.4).
public struct ChoiceRow: Hashable, Sendable, Identifiable {
    public var file: Int
    public var name: String
    public var sentence: String
    /// Nothing but removing it or another model helps: the row is `error_soft`.
    public var blocked: Bool
    /// At most three; "Remove" is last.
    public var offers: [Offer]

    public var id: Int { file }
}

/// What a drag over the chat would do, by the names alone (plan 7.5,
/// `low_view::attach::Drop`).
public struct ComposerDrop: Hashable, Sendable {
    public var attach = 0
    public var mentionFiles = 0
    public var mentionFolders = 0

    public init(attach: Int = 0, mentionFiles: Int = 0, mentionFolders: Int = 0) {
        self.attach = attach
        self.mentionFiles = mentionFiles
        self.mentionFolders = mentionFolders
    }

    /// "Drop to attach 2 files", "Drop to mention 1 folder", "Drop to attach 2 files and
    /// mention 1" (`low_view::attach::drop_words`).
    public var words: String {
        let mention = mentionFiles + mentionFolders
        if attach == 0 && mention == 0 { return "Drop to add files" }
        let files = ComposerFiles.plural(attach, "file", "files")
        if mention == 0 { return "Drop to attach \(files)" }
        if attach > 0 { return "Drop to attach \(files) and mention \(mention)" }
        switch (mentionFiles, mentionFolders) {
        case (let f, 0): return "Drop to mention " + ComposerFiles.plural(f, "file", "files")
        case (0, let g): return "Drop to mention " + ComposerFiles.plural(g, "folder", "folders")
        case (let f, let g):
            return "Drop to mention " + ComposerFiles.plural(f, "file", "files") + " and "
                + ComposerFiles.plural(g, "folder", "folders")
        }
    }
}

/// The rules and words of attached files that the app says itself.
public enum ComposerFiles {
    /// Files a message takes (`[limits] files_per_message`).
    public static let limit = 10
    /// How long reading may take before the tile says so (`[limits] stage_quiet_ms`).
    public static let quiet: Duration = .milliseconds(300)
    /// Buttons in a choice row.
    public static let offersPerRow = 3
    /// Choice rows shown; more are counted in a line (`[limits] choice_rows`).
    public static let choiceRows = 2
    /// A paste longer than this many lines or characters becomes a file
    /// (`[limits] paste_file_lines`, `paste_file_chars`).
    public static let pasteLines = 60
    public static let pasteChars = 6000

    /// A pasted image's name.
    public static let pastedImage = "Pasted image"
    /// A long paste's name.
    public static let pastedText = "Pasted text"
    /// The picker's title, button and message (plan 7.2).
    public static let pickerTitle = "Attach files"
    public static let pickerButton = "Attach"
    public static let pickerMessage = "Images, PDFs, documents, spreadsheets, text and code"
    /// The add button's tooltip.
    public static let addTooltip = "Add files, mentions and commands"
    /// The idle hint's last part (5.18), the first to go.
    public static let idleHint = "drop or paste files"

    /// "1 file", "3 files", with thousands separated.
    public static func plural(_ n: Int, _ one: String, _ many: String) -> String {
        "\(TranscriptFormat.count(n)) \(n == 1 ? one : many)"
    }

    /// The toast when more files came than a message takes.
    public static func tooMany(_ leftOut: Int) -> String {
        "A message takes at most \(limit) files; \(TranscriptFormat.count(leftOut)) "
            + (leftOut == 1 ? "was" : "were") + " left out."
    }

    /// The toast that counts files LOW could not read.
    public static func leftOut(_ n: Int) -> String {
        n == 1 ? "1 file was left out" : "\(TranscriptFormat.count(n)) files were left out"
    }

    /// The announcement when a file is added: "Attached Pasted image".
    public static func attached(_ name: String) -> String { "Attached \(name)" }

    /// The status line while a file is read.
    public static func readingLine(_ name: String) -> String { "Reading \(name)…" }

    /// The status line while a file waits for a choice.
    public static func chooseLine(_ name: String) -> String { "Choose how to send \(name)" }

    /// Send's tooltip while a file holds it.
    public static func sendWaits(_ name: String, choice: Bool) -> String {
        choice ? chooseLine(name) : "Waiting for \(name)"
    }

    /// A tile's line while its file is read: "Reading…", "Reading page 37 of 120".
    public static func readingFacts(_ progress: AttachProgress?) -> String {
        guard let done = progress?.done, let total = progress?.total else { return "Reading…" }
        return "Reading page \(TranscriptFormat.count(max(done, 1))) of "
            + TranscriptFormat.count(total)
    }

    /// "2 more files need a choice", under the rows shown.
    public static func moreChoices(_ n: Int) -> String {
        n == 1
            ? "1 more file needs a choice" : "\(TranscriptFormat.count(n)) more files need a choice"
    }

    /// A choice button's name for assistive technology: its label with "to" for a dash and
    /// without the tokens in brackets ("Send pages 1 to 58", "Send as text").
    public static func spoken(_ label: String) -> String {
        var words = label
        if words.hasSuffix(")"), let open = words.range(of: " (", options: .backwards) {
            words = String(words[..<open.lowerBound])
        }
        return words.replacingOccurrences(of: "–", with: " to ")
    }

    /// The group's value: "3 files, about 45K tokens".
    public static func groupValue(files: Int, tokens: Int?) -> String {
        let n = plural(files, "file", "files")
        guard let tokens else { return n }
        return "\(n), about \(StatusFormat.tokens(tokens)) tokens"
    }

    // MARK: Kinds by name

    static let images: Set<String> = [
        "png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "tif", "tiff", "bmp",
    ]
    static let office: Set<String> = [
        "docx", "doc", "xlsx", "xls", "xlsm", "ods", "pptx", "ppt", "odt", "odp", "rtf",
    ]
    static let sheets: Set<String> = ["xlsx", "xls", "xlsm", "ods", "csv", "tsv"]
    static let slides: Set<String> = ["pptx", "ppt", "odp", "key"]
    /// Kinds the host refuses with its own sentence; a drop attaches them so it can say so.
    static let binaries: Set<String> = [
        "mp4", "mov", "m4v", "avi", "mkv", "webm", "mp3", "wav", "m4a", "aac", "flac", "ogg",
        "zip", "tar", "gz", "tgz", "7z", "rar", "dmg", "pages", "numbers", "key", "exe",
    ]

    /// A file's kind, guessed from its name until the host has read it.
    public static func kind(of path: String) -> AttachKind {
        let ext = URL(fileURLWithPath: path).pathExtension.lowercased()
        if images.contains(ext) { return .image }
        if ext == "pdf" { return .pdf }
        if sheets.contains(ext) { return .sheet }
        if slides.contains(ext) { return .slides }
        if office.contains(ext) { return .doc }
        return .text
    }

    /// What a dropped path becomes (plan 7.5).
    public enum Route: Hashable, Sendable {
        /// Attached to the message.
        case attach
        /// A text file inside the project: an `@path` mention, as before.
        case mentionFile
        /// A folder: an `@path/` mention.
        case mentionFolder
    }

    /// The route of a dropped path: a folder (its path ends in `/`) is mentioned; a file
    /// the model reads as text inside the project is mentioned; anything else is attached.
    public static func route(_ path: String, project: String) -> Route {
        if path.hasSuffix("/") { return .mentionFolder }
        let ext = URL(fileURLWithPath: path).pathExtension.lowercased()
        let attached =
            images.contains(ext) || ext == "pdf" || office.contains(ext)
            || binaries.contains(ext)
        if attached { return .attach }
        let root = project.hasSuffix("/") ? project : project + "/"
        return !project.isEmpty && path.hasPrefix(root) ? .mentionFile : .attach
    }

    /// What a drag of `paths` would do.
    public static func drop(_ paths: [String], project: String) -> ComposerDrop {
        var out = ComposerDrop()
        for path in paths {
            switch route(path, project: project) {
            case .attach: out.attach += 1
            case .mentionFile: out.mentionFiles += 1
            case .mentionFolder: out.mentionFolders += 1
            }
        }
        out.attach = min(out.attach, limit)
        return out
    }

    /// A paste of `text` this long becomes a file.
    public static func pastesAsFile(_ text: String) -> Bool {
        guard text.count > pasteChars else {
            return text.split(separator: "\n", omittingEmptySubsequences: false).count
                > pasteLines
        }
        return true
    }

    /// The name of a pasted file: `paste-20261130-101512.png`, then `-2`, `-3` when the
    /// folder already has one from the same second.
    public static func pasteName(_ date: Date, kind: String, taken: (String) -> Bool) -> String {
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.timeZone = TimeZone(identifier: "UTC")
        format.dateFormat = "yyyyMMdd-HHmmss"
        let stem = "paste-" + format.string(from: date)
        var name = "\(stem).\(kind)"
        var n = 2
        while taken(name) {
            name = "\(stem)-\(n).\(kind)"
            n += 1
        }
        return name
    }

    /// The type of an image's first bytes: `png` or `jpg`; `nil` for anything else.
    public static func imageType(_ head: Data) -> String? {
        let bytes = [UInt8](head.prefix(8))
        if bytes == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A] { return "png" }
        if bytes.count >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
            return "jpg"
        }
        return nil
    }

    // MARK: The model picker (plan 7.10)

    /// Providers by their id, as the picker's line names them.
    static let providers: [String: String] = [
        "anthropic": "Anthropic", "openai": "OpenAI", "chatgpt": "OpenAI", "google": "Google",
        "gemini": "Google", "mistral": "Mistral", "openrouter": "OpenRouter", "xai": "xAI",
        "deepseek": "DeepSeek", "groq": "Groq", "ollama": "Ollama", "venice": "Venice",
    ]

    /// The provider a model's files would go to: "OpenAI"; `nil` for this computer.
    public static func provider(of model: String) -> String? {
        guard let slash = model.firstIndex(of: "/") else { return nil }
        let id = String(model[..<slash])
        if id == "local" { return nil }
        return providers[id] ?? id
    }

    /// What choosing `model` does with the chat's files, the first that applies: it cannot
    /// read some, it sends them to another provider, it changes a file's form. `plans` are
    /// `attach.plan`'s for that model, of `files` (name and kind) in order; `now` the plans
    /// of the session's own model, when known.
    public static func pickerLine(
        model: String, current: String, files: [(name: String, kind: AttachKind)],
        plans: [FilePlan], now: [FilePlan]?
    ) -> String? {
        guard !files.isEmpty, model != current else { return nil }
        let unread = zip(files, plans).filter { $0.1.sent == .leftOut || $0.1.level == .error }
        if !unread.isEmpty {
            let images = unread.filter { $0.0.kind == .image }.count
            let what =
                images == unread.count
                ? plural(images, "image", "images") : plural(unread.count, "file", "files")
            return "Can't read \(what) in this chat"
        }
        if let to = provider(of: model), provider(of: current) != to {
            return "Sends this chat's \(plural(files.count, "file", "files")) to \(to)"
        }
        if let now {
            for (i, plan) in plans.enumerated() where i < now.count && i < files.count {
                if plan.sent == .text && now[i].sent != .text {
                    return "Reads \(files[i].name) as text"
                }
            }
        }
        return nil
    }
}
