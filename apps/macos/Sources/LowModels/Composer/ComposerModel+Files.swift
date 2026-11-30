import Foundation
import LowClient
import LowProtocol

/// A file to add to the tray: a path on this computer, the name to show when not its own,
/// and whether it is the app's own temporary copy (a paste), which the host moves in.
public struct FileSource: Hashable, Sendable {
    public var path: String
    public var name: String?
    public var temp: Bool
    /// A long paste's text, for "Insert as text instead".
    public var text: String?

    public init(path: String, name: String? = nil, temp: Bool = false, text: String? = nil) {
        self.path = path
        self.name = name
        self.temp = temp
        self.text = text
    }
}

// The tray (plan-attachments 7.3 to 7.7): adding files, the choices, the plans, dropping
// and pasting. A tile appears at once; `attach.stage` reads the file off the main actor in
// the host, and `attach.plan` says how it goes to the model.
extension ComposerModel {
    /// The app's last file token: tokens are unique in the app, so `attach.progress` finds
    /// its tile whichever session staged it.
    static var lastToken = 0

    /// Send waits for a file: "Waiting for report.pdf", "Choose how to send manual.pdf".
    public var filesWait: String? {
        guard let file = files.first(where: \.holds) else { return nil }
        return ComposerFiles.sendWaits(file.name, choice: file.choice != nil)
    }

    /// The status line's words for the tray: a file being read, one that waits for a
    /// choice, else the total (`FileTotal.line`).
    public var filesLine: String? {
        guard !files.isEmpty else { return nil }
        if let file = files.first(where: { $0.staged == nil }) {
            return ComposerFiles.readingLine(file.name)
        }
        if let file = files.first(where: { $0.choice != nil }) {
            return ComposerFiles.chooseLine(file.name)
        }
        return fileTotal?.line
    }

    /// The choice rows: one for each file that waits for a choice.
    public var choiceRows: [ChoiceRow] { files.compactMap(\.choice) }

    /// What the tray adds to the context, for the meter's pending share.
    public var pendingTokens: Int? {
        guard !files.isEmpty, let total = fileTotal?.tokens, total > 0 else { return nil }
        return total
    }

    /// The tray's value for assistive technology: "3 files, about 45K tokens".
    public var trayValue: String {
        ComposerFiles.groupValue(files: files.count, tokens: fileTotal?.tokens)
    }

    // MARK: Adding

    /// Files from the picker: each is attached, also a text file inside the project.
    /// Returns how many were taken.
    @discardableResult
    public func attach(_ urls: [URL]) -> Int {
        let taken = addFiles(urls.map { FileSource(path: $0.path) })
        requestFocus()
        return taken
    }

    /// Add files to the tray: a tile for each at once, then `attach.stage`. A message takes
    /// ten; a toast counts the rest. A file the host does not take leaves the tray, and the
    /// status line says why (the last one's reason; a toast counts more). Returns how many
    /// were taken.
    @discardableResult
    public func addFiles(_ sources: [FileSource]) -> Int {
        guard !sources.isEmpty else { return 0 }
        fileNote = nil
        let room = max(ComposerFiles.limit - files.count, 0)
        let taken = Array(sources.prefix(room))
        if sources.count > taken.count {
            onToast?(ComposerFiles.tooMany(sources.count - taken.count))
        }
        guard !taken.isEmpty else { return 0 }
        var stage: [StageFile] = []
        for source in taken {
            Self.lastToken += 1
            let token = Self.lastToken
            let name = source.name ?? URL(fileURLWithPath: source.path).lastPathComponent
            files.append(
                TrayFile(
                    id: token, name: name, origin: source.temp ? nil : source.path,
                    pastedText: source.text))
            stage.append(
                StageFile(token: token, path: source.path, name: source.name, temp: source.temp))
        }
        let tokens = Set(stage.map(\.token))
        // A file read within `stage_quiet_ms` never shows the reading state.
        let ticker = env.ticker
        Task { [weak self] in
            await ticker.sleep(until: ticker.now() + ComposerFiles.quiet)
            self?.markSlow(tokens)
        }
        run(ordered: false) { [self] in
            do {
                let outcomes = try await client.stage(stage)
                staged(outcomes, tokens: tokens)
            } catch {
                files.removeAll { tokens.contains($0.id) }
                fileNote = ComposerModel.words(error)
            }
            await replanNow()
        }
        return taken.count
    }

    /// What `attach.stage` answered.
    private func staged(_ outcomes: [StageOutcome], tokens: Set<Int>) {
        var refused: [String] = []
        for outcome in outcomes {
            // Removed while it was read.
            guard let i = files.firstIndex(where: { $0.id == outcome.token }) else { continue }
            if let file = outcome.file {
                files[i].staged = file
                files[i].send = FileSend(blob: file.blob, name: files[i].name)
                files[i].progress = nil
                announcement = ComposerFiles.attached(files[i].name)
            } else {
                refused.append(outcome.refused ?? "\(files[i].name) could not be read.")
                files.remove(at: i)
            }
        }
        // A token the host did not answer is not in the store.
        let answered = Set(outcomes.map(\.token))
        files.removeAll { tokens.contains($0.id) && !answered.contains($0.id) }
        if let last = refused.last { fileNote = last }
        if refused.count > 1 { onToast?(ComposerFiles.leftOut(refused.count)) }
    }

    private func markSlow(_ tokens: Set<Int>) {
        for i in files.indices where tokens.contains(files[i].id) && files[i].staged == nil {
            files[i].slow = true
        }
    }

    /// How far the host has got reading a file (`attach.progress`); another session's
    /// token is not in this tray.
    public func progress(_ p: AttachProgress) {
        guard let i = files.firstIndex(where: { $0.id == p.token }), files[i].staged == nil
        else { return }
        files[i].progress = p
    }

    /// A stored file again ("Attach again"), by its blob.
    public func attachAgain(blob: String, name: String) {
        guard files.count < ComposerFiles.limit else {
            onToast?(ComposerFiles.tooMany(1))
            return
        }
        Self.lastToken += 1
        let token = Self.lastToken
        files.append(TrayFile(id: token, name: name))
        run(ordered: false) { [self] in
            do {
                let file = try await client.attachAgain(blob: blob)
                if let i = files.firstIndex(where: { $0.id == token }) {
                    files[i].staged = file
                    files[i].send = FileSend(blob: file.blob, name: name)
                }
            } catch {
                files.removeAll { $0.id == token }
                fileNote = ComposerModel.words(error)
            }
            await replanNow()
        }
        requestFocus()
    }

    /// An image pasted, as PNG or JPEG data: written to the paste folder, then attached as
    /// "Pasted image".
    @discardableResult
    public func paste(image data: Data) -> Bool {
        guard let type = ComposerFiles.imageType(data) else { return false }
        guard let url = writePaste(data, kind: type) else { return false }
        return addFiles([FileSource(path: url.path, name: ComposerFiles.pastedImage, temp: true)])
            == 1
    }

    /// Text pasted that is too long to insert: written to the paste folder, then attached
    /// as "Pasted text"; its menu offers to insert it instead.
    @discardableResult
    public func paste(longText text: String) -> Bool {
        guard let url = writePaste(Data(text.utf8), kind: "txt") else { return false }
        return addFiles([
            FileSource(path: url.path, name: ComposerFiles.pastedText, temp: true, text: text)
        ]) == 1
    }

    /// Where a paste is written: `pasteFolder`, else `<cache>/paste/` of the host.
    public var pasteDirectory: URL? {
        if let pasteFolder { return pasteFolder }
        guard let cache = env.info.hello?.paths.cache, !cache.isEmpty else { return nil }
        return URL(fileURLWithPath: cache, isDirectory: true)
            .appendingPathComponent("paste", isDirectory: true)
    }

    private func writePaste(_ data: Data, kind: String) -> URL? {
        guard let folder = pasteDirectory else { return nil }
        let manager = FileManager.default
        do {
            try manager.createDirectory(at: folder, withIntermediateDirectories: true)
            let name = ComposerFiles.pasteName(env.clock.now(), kind: kind) {
                manager.fileExists(atPath: folder.appendingPathComponent($0).path)
            }
            let url = folder.appendingPathComponent(name)
            try data.write(to: url)
            return url
        } catch {
            fileNote = ComposerModel.words(error)
            return nil
        }
    }

    // MARK: Dropping

    /// Files dragged over the chat area (their paths, a folder's ending in `/`), or `nil`
    /// when the drag left or ended. Nothing is read until the drop.
    public func dragging(_ paths: [String]?) {
        let next = paths.flatMap { $0.isEmpty ? nil : ComposerFiles.drop($0, project: cwd) }
        if dropping != next { dropping = next }
    }

    /// Files dropped on the chat area: each by its route (plan 7.5). Images, PDFs, Office
    /// files and text from outside the project are attached; text inside the project and
    /// folders are mentioned, as before.
    public func drop(_ paths: [String]) {
        dropping = nil
        var attach: [String] = []
        var mention: [String] = []
        for path in paths {
            if ComposerFiles.route(path, project: cwd) == .attach {
                attach.append(path)
            } else {
                mention.append(path)
            }
        }
        if !attach.isEmpty { addFiles(attach.map { FileSource(path: $0) }) }
        if !mention.isEmpty { self.mention(mention) }
        requestFocus()
    }

    // MARK: The tray's choices

    /// A choice row's button: the file goes as the offer says, or leaves, or the model
    /// picker opens.
    public func choose(_ offer: Offer, for id: Int) {
        switch offer.id {
        case .remove: removeFile(id)
        case .model: openPicker(.model)
        default:
            guard var send = offer.send, let i = files.firstIndex(where: { $0.id == id }) else {
                return
            }
            send.name = send.name ?? files[i].name
            files[i].send = send
            replan()
        }
    }

    /// The tile's "Send as" and "Choose pages…": the form, and the pages when not all.
    public func setForm(_ form: FileForm, pages: ClosedRange<Int>? = nil, for id: Int) {
        guard let i = files.firstIndex(where: { $0.id == id }), var send = files[i].send else {
            return
        }
        send.form = form
        send.part = pages.map { FilePart(pages: $0) }
        files[i].send = send
        replan()
    }

    /// The tile's "Image size": the long edge, or `nil` for automatic.
    public func setEdge(_ edge: Int?, for id: Int) {
        guard let i = files.firstIndex(where: { $0.id == id }), var send = files[i].send else {
            return
        }
        send.edge = edge
        files[i].send = send
        replan()
    }

    /// A tile's close button and its menu's Remove.
    public func removeFile(_ id: Int) {
        guard files.contains(where: { $0.id == id }) else { return }
        files.removeAll { $0.id == id }
        fileNote = nil
        if files.isEmpty {
            planRound += 1
            fileTotal = nil
        } else {
            replan()
        }
    }

    /// "Insert as text instead" on a long paste's tile.
    public func insertInstead(_ id: Int) {
        guard let file = files.first(where: { $0.id == id }), let text = file.pastedText else {
            return
        }
        removeFile(id)
        insertText(text)
    }

    /// Focus moves to the tray (Tab from the text, "Go to the attached files").
    public func focusTray() {
        guard !files.isEmpty else { return }
        trayFocusRequest += 1
    }

    // MARK: Plans

    /// Ask `attach.plan` again for the tray, after a change.
    func replan() {
        run(ordered: false) { [self] in await replanNow() }
    }

    /// How each file of the tray goes to the session's model, and what they cost.
    func replanNow() async {
        planRound += 1
        let round = planRound
        let ready = files.filter { $0.send != nil }
        guard !ready.isEmpty else {
            if files.isEmpty { fileTotal = nil }
            return
        }
        do {
            let planned = try await client.plan(
                holdsMessage ? nil : session, model: holdsMessage ? model : nil,
                files: ready.compactMap(\.send))
            guard round == planRound else { return }
            for (file, plan) in zip(ready, planned.plans) {
                if let i = files.firstIndex(where: { $0.id == file.id }) { files[i].plan = plan }
            }
            fileTotal = planned.total
        } catch {
            guard round == planRound else { return }
            fileNote = ComposerModel.words(error)
        }
    }

    // MARK: The model picker (plan 7.10)

    /// The files of this chat that a model change concerns: the conversation's, then the
    /// tray's.
    var chatFiles: [(send: FileSend, name: String, kind: AttachKind)] {
        let sent = conversationFiles.filter { $0.state == nil }.map {
            (send: FileSend(blob: $0.blob, name: $0.name), name: $0.name, kind: $0.kind)
        }
        let tray = files.compactMap { file in
            file.send.map { (send: $0, name: file.name, kind: file.kind) }
        }
        return sent + tray
    }

    /// Fill `pickerFileLines` for the picker's models: what choosing each does with the
    /// chat's files. Nothing is asked when the chat has none.
    public func loadPickerLines(for models: [String]) async {
        let all = chatFiles
        guard !all.isEmpty else {
            if !pickerFileLines.isEmpty { pickerFileLines = [:] }
            return
        }
        let sends = all.map(\.send)
        let named = all.map { (name: $0.name, kind: $0.kind) }
        let now = try? await client.plan(session, files: sends).plans
        var lines: [String: String] = [:]
        for id in models where id != model {
            guard let plans = try? await client.plan(nil, model: id, files: sends).plans else {
                continue
            }
            lines[id] = ComposerFiles.pickerLine(
                model: id, current: model, files: named, plans: plans, now: now)
        }
        if lines != pickerFileLines { pickerFileLines = lines }
    }

    /// An error's words for the status line.
    static func words(_ error: Error) -> String {
        if let rpc = error as? RPCError { return rpc.message }
        return "\(error)"
    }
}

extension ComposerModel {
    /// Low-memory mode: no thumbnails.
    public var lowMemory: Bool { env.info.lowMemory }

    /// The tray's files for Quick Look: a path the host made under each file's own name
    /// (`attach.preview`), else the file where it came from.
    public func previewItems() async -> [URL] {
        var out: [URL] = []
        for file in files {
            guard let staged = file.staged else { continue }
            if let path = try? await client.previewPath(blob: staged.blob, name: file.name),
                FileManager.default.fileExists(atPath: path)
            {
                out.append(URL(fileURLWithPath: path))
            } else if let origin = file.origin {
                out.append(URL(fileURLWithPath: origin))
            }
        }
        return out
    }
}
