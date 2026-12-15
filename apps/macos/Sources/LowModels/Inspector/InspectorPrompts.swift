import Foundation
import LowProtocol

/// A revert waiting for the user's yes (ui-spec 6.9): one file, asked in a popover, or
/// every file, asked in a dialog that lists them.
public struct RevertConfirmation: Equatable, Sendable {
    public enum Scope: Equatable, Sendable {
        /// From the `undo` button on a file's row or in the file header.
        case file(ChangedFile)
        /// "Revert all…".
        case all([ChangedFile])
    }

    public var scope: Scope
    /// A turn is running: the revert waits for it to end.
    public var duringTurn: Bool

    public init(_ scope: Scope, duringTurn: Bool) {
        self.scope = scope
        self.duringTurn = duringTurn
    }

    /// The files it reverts, in the order of the Changes list.
    public var files: [ChangedFile] {
        switch scope {
        case .file(let file): [file]
        case .all(let files): files
        }
    }

    /// One file the session created: reverting deletes it.
    public var isDeletion: Bool {
        if case .file(let file) = scope { return file.created }
        return false
    }

    /// The question: "Revert src/lexer.rs?", "Delete tests/lexer_peek.rs?", or for every
    /// file "Revert 2 files?".
    public var title: String {
        switch scope {
        case .file(let file): file.created ? "Delete \(file.path)?" : "Revert \(file.path)?"
        case .all(let files): "\(RevertConfirmation.revertFiles(files.count))?"
        }
    }

    /// What follows the question in the popover; during a turn it adds that the revert
    /// waits. `nil` for the dialog, whose list says what happens to each file.
    public var message: String? {
        guard case .file(let file) = scope else { return nil }
        var text =
            file.created
            ? "This session created it."
            : "It goes back to its content before this session. LOW tells the model."
        if duringTurn { text += " It is reverted when the current turn ends." }
        return text
    }

    /// The main button: "Revert", "Delete file" (danger), "Revert 2 files" (solid danger).
    public var action: String {
        switch scope {
        case .file(let file): file.created ? "Delete file" : "Revert"
        case .all(let files): RevertConfirmation.revertFiles(files.count)
        }
    }

    /// What happens to a file: "restored", or "deleted" for one the session created.
    public static func outcome(_ file: ChangedFile) -> String {
        file.created ? "deleted" : "restored"
    }

    private static func revertFiles(_ n: Int) -> String {
        n == 1 ? "Revert 1 file" : "Revert \(n) files"
    }
}

/// The three choices of the rewind dialog (6.10), and the flags each sends.
public enum RewindChoice: String, CaseIterable, Hashable, Sendable {
    case conversationAndFiles
    case conversationOnly
    case filesOnly

    public var label: String {
        switch self {
        case .conversationAndFiles: "Conversation and files"
        case .conversationOnly: "Conversation only"
        case .filesOnly: "Files only"
        }
    }

    /// `Op.rewind`'s `conversation`.
    public var conversation: Bool { self != .filesOnly }
    /// `Op.rewind`'s `files`.
    public var files: Bool { self != .conversationOnly }
}

/// The rewind dialog while it is open (6.10).
public struct RewindState: Equatable, Sendable {
    /// The user cell's item to go back to.
    public var to: ItemID
    /// The message's first line, shown under the title.
    public var message: String
    /// The whole message, which goes back into the composer after a rewind.
    public var text: String
    public var choice: RewindChoice
    /// The answer to `Op.rewindPreview`: the files a rewind with files would put back.
    /// `nil` while it is on its way.
    public var files: [ChangedFile]?
    /// The host could not answer the preview (an older host): the list is left out.
    public var previewFailed: Bool
    /// The preview's notes (plan-windows-shell 2.4): what commands it also undoes, what it
    /// stops and cannot put back. `lines` gives those of the choice made.
    public var notes: [String] = []

    public init(
        to: ItemID, message: String, choice: RewindChoice = .conversationAndFiles,
        files: [ChangedFile]? = nil, previewFailed: Bool = false
    ) {
        self.to = to
        self.message = RewindState.firstLine(message)
        self.text = message
        self.choice = choice
        self.files = files
        self.previewFailed = previewFailed
    }

    public static let title = "Rewind to this message?"
    public static let noFiles = "No files change."
    public static let action = "Rewind"
    /// Why the main button is disabled during a turn.
    public static let stopFirst = "Stop the turn first"

    /// The list's heading: with "Conversation only" the files stay, and the list is drawn
    /// in `text_disabled`.
    public var heading: String {
        choice.files ? "Files that will change" : "Files stay as they are"
    }

    /// The rewind changes files: the main button is a solid danger "Rewind", else a
    /// primary one. While the preview is on its way, a choice with files counts as
    /// changing them.
    public var changesFiles: Bool {
        choice.files && (files.map { !$0.isEmpty } ?? true)
    }

    /// The text above the buttons. "Files only" keeps the conversation, so only its last
    /// sentence applies.
    public var note: String {
        choice.conversation
            ? "Messages after this one leave the conversation. What came before stays in the"
                + " model's cache, so nothing is read again. This cannot be undone."
            : "This cannot be undone."
    }

    /// The preview's notes the dialog shows under the files: every one with the files,
    /// only the background commands' line with "Conversation only".
    public var lines: [String] { ReviewWords.rewindNotes(notes, files: choice.files) }

    /// The counts of a file the rewind restores, as it would change it: "−18", "+4".
    public static func counts(_ file: ChangedFile) -> [String] {
        var out: [String] = []
        if file.added > 0 { out.append("\u{2212}\(file.added)") }
        if file.removed > 0 { out.append("+\(file.removed)") }
        return out
    }

    /// The first line of a message, without the spaces around it.
    public static func firstLine(_ text: String) -> String {
        let line = text.split(separator: "\n", maxSplits: 1, omittingEmptySubsequences: true)
            .first
        return line.map { $0.trimmingCharacters(in: .whitespaces) } ?? ""
    }
}

/// The context commands that ask first (6.1.5): "Compact…" and "Clear…".
public enum ContextCommand: String, Hashable, Sendable {
    case compact
    case clear

    /// The command `Op.command` sends.
    public var command: Command {
        switch self {
        case .compact: .compact
        case .clear: .clear
        }
    }

    /// The popover's confirming button.
    public var action: String {
        switch self {
        case .compact: "Compact"
        case .clear: "Clear"
        }
    }
}
