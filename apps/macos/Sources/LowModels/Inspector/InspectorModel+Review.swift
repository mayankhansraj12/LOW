import Foundation
import LowClient
import LowProtocol

/// A hunk as kept marks name it: its file and `ReviewWords.hunkKey`.
public struct HunkMark: Codable, Hashable, Sendable, Comparable {
    public var path: String
    public var key: String

    public init(path: String, key: String) {
        self.path = path
        self.key = key
    }

    public static func < (a: HunkMark, b: HunkMark) -> Bool {
        (a.path, a.key) < (b.path, b.key)
    }
}

/// Where the Review tab's scroll should go: a file's section, or a hunk of it.
public struct ReviewScroll: Hashable, Sendable {
    public enum Target: Hashable, Sendable {
        case file(String)
        case hunk(HunkMark)
    }

    public var target: Target
    /// Changes with each request, so the same place can be asked for twice.
    public var token: Int

    /// The id the view gives the section or the hunk.
    public var id: String {
        switch target {
        case .file(let path): ReviewScroll.id(file: path)
        case .hunk(let mark): ReviewScroll.id(hunk: mark)
        }
    }

    public static func id(file path: String) -> String { "file:" + path }
    public static func id(hunk mark: HunkMark) -> String { "hunk:\(mark.path)\u{0}\(mark.key)" }
}

/// Lines of one hunk the user clicked, and Shift-clicked to: rows by their ids in the
/// file's diff.
public struct LineSelection: Hashable, Sendable {
    public var path: String
    public var key: String
    public var anchor: Int
    public var end: Int

    public var rows: ClosedRange<Int> { min(anchor, end)...max(anchor, end) }
}

/// The Review tab's actions (plan-frontier 5.2): Keep and Revert on hunks, files and all;
/// line comments and the message that sends them; opening a file at a line; the keys'
/// moves; the counts' filters; review mode.
extension InspectorModel {
    // MARK: What the tab shows

    /// The hunks of the files whose diff is loaded, in the list's order.
    public var loadedHunks: [(path: String, hunk: ReviewHunk)] {
        changes.flatMap { file in
            (files[file.path]?.hunks ?? []).map { (path: file.path, hunk: $0) }
        }
    }

    /// The summary line: "2 of 5 hunks kept · 1 comment", over the diffs loaded; "2 files
    /// changed" before any is.
    public var reviewSummary: String {
        let hunks = loadedHunks
        let keptCount = hunks.filter { isKept($0.path, $0.hunk) }.count
        let words = ReviewWords.summary(
            kept: keptCount, hunks: hunks.count, comments: drafts.count)
        return words.isEmpty ? changesSummary : words
    }

    /// Every hunk loaded is kept.
    public var allKept: Bool {
        let hunks = loadedHunks
        return !hunks.isEmpty && hunks.allSatisfy { isKept($0.path, $0.hunk) }
            && changes.allSatisfy { files[$0.path] != nil }
    }

    public func isKept(_ path: String, _ hunk: ReviewHunk) -> Bool {
        kept.contains(HunkMark(path: path, key: hunk.key))
    }

    /// Every hunk of a file is kept (its header's "Keep file" reads "Kept").
    public func isFileKept(_ path: String) -> Bool {
        guard let file = files[path], !file.hunks.isEmpty else { return false }
        return file.hunks.allSatisfy { isKept(path, $0) }
    }

    /// A hunk shows its lines: not kept, unless opened again; kept ones fold to one line.
    public func isOpen(_ path: String, _ hunk: ReviewHunk) -> Bool {
        let mark = HunkMark(path: path, key: hunk.key)
        return isKept(path, hunk) ? unfolded.contains(mark) : !closedHunks.contains(mark)
    }

    /// The hunk's revert waits for the turn to end ("revert queued").
    public func isQueued(_ path: String, _ hunk: ReviewHunk) -> Bool {
        queuedHunks.contains(HunkMark(path: path, key: hunk.key))
            || queuedReverts.contains(path)
    }

    public func filter(of path: String) -> ReviewFilter { filters[path] ?? .all }

    /// The drafts on a hunk's lines, by the row they follow.
    public func drafts(on path: String) -> [ReviewComment] {
        drafts.filter { $0.path == path }
    }

    // MARK: Keep

    /// A on a hunk, or its bar's Keep: kept, and folded to one line; again: not kept.
    public func toggleKeep(_ path: String, _ hunk: ReviewHunk) {
        let mark = HunkMark(path: path, key: hunk.key)
        if kept.contains(mark) {
            kept.remove(mark)
            unfolded.remove(mark)
        } else {
            kept.insert(mark)
            unfolded.remove(mark)
            closedHunks.remove(mark)
        }
        saveMarks()
    }

    /// "Keep file" (Shift+A): every hunk of the file kept; again when all are: none. A
    /// file whose diff has not come keeps all its hunks once it does.
    public func toggleKeepFile(_ path: String) {
        guard let file = files[path] else {
            keepWhenLoaded.insert(path)
            needDiff(path)
            return
        }
        let marks = file.hunks.map { HunkMark(path: path, key: $0.key) }
        if isFileKept(path) {
            kept.subtract(marks)
        } else {
            kept.formUnion(marks)
        }
        unfolded.subtract(marks)
        saveMarks()
    }

    /// "Keep all": every hunk of every file kept; again when all are: none.
    public func toggleKeepAll() {
        if allKept {
            kept = []
        } else {
            for file in changes {
                if let diff = files[file.path] {
                    kept.formUnion(diff.hunks.map { HunkMark(path: file.path, key: $0.key) })
                } else {
                    keepWhenLoaded.insert(file.path)
                    needDiff(file.path)
                }
            }
        }
        unfolded = []
        saveMarks()
    }

    /// Click on a hunk's bar: its lines shown or folded.
    public func toggleOpen(_ path: String, _ hunk: ReviewHunk) {
        let mark = HunkMark(path: path, key: hunk.key)
        if isKept(path, hunk) {
            if unfolded.remove(mark) == nil { unfolded.insert(mark) }
        } else {
            if closedHunks.remove(mark) == nil { closedHunks.insert(mark) }
        }
        focus(path, hunk)
    }

    /// The file's chevron: its section folded to the header, or open again.
    public func toggleFolded(_ path: String) {
        if folded.remove(path) == nil { folded.insert(path) }
    }

    // MARK: Revert

    /// X on a hunk, or its bar's Revert: `revert_hunks` with the hunk's position in the
    /// diff it was shown in and that diff's `rev`, so the engine reverts nothing when the
    /// file has changed since. During a turn it waits for the turn's end ("revert
    /// queued").
    public func revertHunk(_ path: String, _ hunk: ReviewHunk) async {
        guard let file = files[path], file.hunks.contains(where: { $0.key == hunk.key })
        else { return }
        let mark = HunkMark(path: path, key: hunk.key)
        guard !queuedHunks.contains(mark), !queuedReverts.contains(path) else { return }
        let queued = busy
        if queued { queuedHunks.insert(mark) }
        do {
            try await client.op(
                session, .revertHunks(path: path, rev: file.rev, hunks: [hunk.index]))
        } catch {
            queuedHunks.remove(mark)
        }
    }

    // MARK: Comments

    /// Open the comment field on lines of a file: one line (the gutter's comment button),
    /// or the lines selected (C). An existing draft at the place opens with its words.
    public func beginComment(
        _ path: String, line: Int, end: Int? = nil, side: ReviewSide = .new, code: String
    ) {
        let place = ReviewComment(
            path: path, line: line, end: end.flatMap { $0 > line ? $0 : nil }, side: side,
            code: code)
        composing = drafts.first { $0.id == place.id } ?? place
        typed = nil
    }

    /// The words typed into the open comment field. Kept aside, so a keystroke does not
    /// draw the tab again.
    public func setCommentText(_ text: String) {
        typed = text
    }

    /// "Save comment" (Cmd+Enter): the draft added, or put in place of the one at the same
    /// place; blank words drop it.
    public func saveComment() {
        guard var comment = composing else { return }
        if let typed { comment.text = typed }
        composing = nil
        typed = nil
        drafts.removeAll { $0.id == comment.id }
        guard !comment.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            return
        }
        drafts.append(comment)
        sortDrafts()
    }

    /// "Discard comment" (Esc): the field closes; a saved draft there stays as it was.
    public func discardComment() {
        composing = nil
    }

    /// The close button of a saved comment: dropped.
    public func dropComment(_ comment: ReviewComment) {
        drafts.removeAll { $0.id == comment.id }
        if composing?.id == comment.id { composing = nil }
    }

    /// The message "Send n comments to LOW" sends.
    public var commentMessage: String { ReviewWords.message(drafts) }

    /// "Send n comments to LOW" (Cmd+Enter): one message, which the engine queues during a
    /// turn. The drafts go once the host took it.
    public func sendComments() async {
        if composing != nil { saveComment() }
        let text = commentMessage
        guard !text.isEmpty else { return }
        let sent = drafts
        guard (try? await client.send(session, text: text)) != nil else { return }
        drafts.removeAll { sent.contains($0) }
    }

    /// Drafts in file order (the list's), then by line, removed lines after added ones at
    /// the same number.
    private func sortDrafts() {
        let order = Dictionary(changes.enumerated().map { ($1.path, $0) }) { a, _ in a }
        drafts.sort {
            let a = (order[$0.path] ?? Int.max, $0.line, $0.side == .old ? 1 : 0)
            let b = (order[$1.path] ?? Int.max, $1.line, $1.side == .old ? 1 : 0)
            return a < b
        }
    }

    // MARK: Selecting lines

    /// A click on a line selects it; Shift-click selects from the last click to it, in the
    /// same hunk. The keys then act on its hunk.
    public func selectLine(_ path: String, _ hunk: ReviewHunk, _ row: DiffRow, extend: Bool) {
        focus(path, hunk)
        if extend, let s = lineSelection, s.path == path, s.key == hunk.key {
            lineSelection?.end = row.id
        } else {
            lineSelection = LineSelection(path: path, key: hunk.key, anchor: row.id, end: row.id)
        }
    }

    public func isSelected(_ path: String, _ hunk: ReviewHunk, _ row: DiffRow) -> Bool {
        guard let s = lineSelection, s.path == path, s.key == hunk.key else { return false }
        return s.rows.contains(row.id)
    }

    /// C, the gutter's comment button: the comment field on the lines selected, or on the
    /// focused hunk's first changed line. Removed lines alone are named by their old
    /// numbers; otherwise the new numbers of the lines that are in the file now.
    public func commentOnSelection() {
        if let s = lineSelection, let hunk = files[s.path]?.hunk(key: s.key) {
            let rows = hunk.rows.filter { s.rows.contains($0.id) }
            comment(on: rows, path: s.path)
        } else if let (path, hunk) = focused {
            let first = hunk.rows.first { $0.kind == .added || $0.kind == .removed }
            comment(on: [first ?? hunk.rows.first].compactMap { $0 }, path: path)
        }
    }

    private func comment(on rows: [DiffRow], path: String) {
        let kept = rows.filter { $0.kind != .note }
        guard let first = kept.first else { return }
        if kept.allSatisfy({ $0.kind == .removed }) {
            let lines = kept.compactMap(\.old)
            guard let line = lines.first else { return }
            beginComment(path, line: line, end: lines.last, side: .old, code: first.text)
        } else {
            let now = kept.filter { $0.kind != .removed }
            let lines = now.compactMap(\.new)
            guard let line = lines.first else { return }
            beginComment(path, line: line, end: lines.last, side: .new, code: now[0].text)
        }
    }

    // MARK: Opening a file

    /// The path, or O: open the file at a line with `[app] editor` (`code -g
    /// {path}:{line}`), else with the system's default application. Without a line, the
    /// first changed line of the file's first hunk.
    public func open(_ path: String, line: Int? = nil) async {
        guard fileExists(url(of: path)) else {
            onToast?(InspectorModel.openFailed(path))
            return
        }
        let line = line ?? files[path]?.hunks.first?.newStart
        let editor = (try? await client.settings())?.value("app.editor")?.stringValue
        if let editor,
            let command = InspectorModel.editorCommand(
                editor, path: url(of: path).path, line: line),
            runEditor(command.program, command.arguments)
        {
            return
        }
        openFile(path)
    }

    /// The toast when a file of the Review tab is gone (`low_app::fx_review::open`): "Could
    /// not open src/lexer.rs: it is not there any more".
    public nonisolated static func openFailed(_ path: String) -> String {
        "Could not open \(path): it is not there any more"
    }

    /// The program and arguments `[app] editor` runs for `path` at `line`: the template
    /// split at white space, each `{path}` and `{line}` filled in (`{line}` is 1 without
    /// one), no shell (`low_app::fx_review::command`). Nil for a blank template.
    public nonisolated static func editorCommand(_ template: String, path: String, line: Int?)
        -> (program: String, arguments: [String])?
    {
        let line = String(line ?? 1)
        let parts = template.split(whereSeparator: { $0 == " " || $0 == "\t" || $0 == "\n" })
            .map {
                $0.replacingOccurrences(of: "{path}", with: path)
                    .replacingOccurrences(of: "{line}", with: line)
            }
        guard let program = parts.first else { return nil }
        return (program, Array(parts.dropFirst()))
    }

    /// Starts a program found on the PATH, not waited for.
    public static func spawn(_ program: String, _ arguments: [String]) -> Bool {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/env")
        process.arguments = [program] + arguments
        process.standardInput = FileHandle.nullDevice
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        do {
            try process.run()
            return true
        } catch {
            return false
        }
    }

    // MARK: Moving with the keys

    /// The keys act on this hunk (a click on its bar or a line, N, P).
    public func focus(_ path: String, _ hunk: ReviewHunk) {
        selectedPath = path
        focusedHunk = HunkMark(path: path, key: hunk.key)
    }

    /// N and P: the next or previous hunk over every loaded file, scrolled to.
    public func moveHunk(forward: Bool) {
        let hunks = loadedHunks
        guard !hunks.isEmpty else {
            moveFile(forward: forward)
            return
        }
        let at = focusedHunk.flatMap { mark in
            hunks.firstIndex { $0.path == mark.path && $0.hunk.key == mark.key }
        }
        let to: Int
        if let at {
            to = min(max(at + (forward ? 1 : -1), 0), hunks.count - 1)
        } else {
            to = forward ? 0 : hunks.count - 1
        }
        reach(hunks[to].path, hunks[to].hunk)
    }

    /// Shift+N and Shift+P: the next or previous file.
    public func moveFile(forward: Bool) {
        guard !changes.isEmpty else { return }
        let at = selectedPath.flatMap { path in changes.firstIndex { $0.path == path } }
        let to: Int
        if let at {
            to = min(max(at + (forward ? 1 : -1), 0), changes.count - 1)
        } else {
            to = forward ? 0 : changes.count - 1
        }
        select(changes[to].path)
    }

    /// The summary's "Next hunk to review": the first hunk not kept after the one the
    /// keys are on, then from the top; a file whose diff has not come is opened and
    /// scrolled to.
    public func nextHunkToReview() {
        let hunks = loadedHunks
        let at =
            focusedHunk.flatMap { mark in
                hunks.firstIndex { $0.path == mark.path && $0.hunk.key == mark.key }
            } ?? -1
        let order = Array(hunks[(at + 1)...]) + Array(hunks[..<(at + 1)])
        if let next = order.first(where: { !isKept($0.path, $0.hunk) }) {
            reach(next.path, next.hunk)
        } else if let waiting = changes.first(where: { files[$0.path] == nil }) {
            select(waiting.path)
        }
    }

    /// A hunk reached with the keys: the keys act on it, its file and it are open, and it
    /// is scrolled to.
    func reach(_ path: String, _ hunk: ReviewHunk) {
        focus(path, hunk)
        folded.remove(path)
        scroll(to: .hunk(HunkMark(path: path, key: hunk.key)))
    }

    func scroll(to target: ReviewScroll.Target) {
        scrollToken += 1
        scrollRequest = ReviewScroll(target: target, token: scrollToken)
    }

    /// The focused hunk, if its file's diff is loaded.
    public var focused: (path: String, hunk: ReviewHunk)? {
        guard let mark = focusedHunk, let hunk = files[mark.path]?.hunk(key: mark.key) else {
            return nil
        }
        return (mark.path, hunk)
    }

    // MARK: Filters and mode

    /// A count in a file's header: only its added (or removed) lines; again: all.
    public func toggleFilter(_ path: String, _ filter: ReviewFilter) {
        filters[path] = self.filter(of: path) == filter ? nil : filter
    }

    /// The tab bar's "Review mode", and Esc in it.
    public func setReviewMode(_ on: Bool) {
        if reviewMode != on { reviewMode = on }
    }
}
