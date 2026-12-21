import Foundation
import LowProtocol

// A session's background commands (`bash` with `background`, plan-windows-shell 2.3), as
// `low_view::procs` words them for egui and the terminal: the "Background commands"
// section at the top of the Agents tab (owner decision 8), a command's row and detail, the
// status line's count, the `bash` row's tag and its card's line, and the close dialog's
// sentence. `tests/fixtures/ui/agents.json`'s `processes` holds the cases both sides meet
// (`ProcessWordsTests`).

/// The background commands' words, as `low_view::words` has them.
public enum ProcessWordsText {
    /// `BG_SECTION`: the section's title, and its accessible name.
    public static let section = "Background commands"
    /// `PROC_STOPPED`.
    public static let stopped = "stopped"
    /// `PROC_STOPPED_CLOSED`.
    public static let stoppedClosed = "stopped when the session closed"
    /// `SHOW_OUTPUT`, `COPY_COMMAND`, `STOP_ALL`, `STOP`.
    public static let showOutput = "Show output"
    public static let copyCommand = "Copy command"
    public static let stopAll = "Stop all"
    public static let stop = "Stop"
    /// `KEEP_RUNNING_IN_BACKGROUND`: a running `bash` call's card (`Op.backgroundCall`).
    public static let keepRunning = "Keep running in the background"
    /// `CLOSE_AND_STOP`: the close dialog's button.
    public static let closeAndStop = "Close and stop"
    /// The detail's "Output" fact (`PROC_FACT_OUTPUT`).
    public static let factOutput = "Output"
    /// The output's empty state (`NO_OUTPUT_YET`).
    public static let noOutput = "No output yet."
    /// What is said after Stop and Stop all (`PROC_STOPPED_SAID`).
    public static let stoppedSaid = "Stopped"

    /// "Background commands · 2 running" (`BG_SECTION_RUNNING`).
    public static func sectionRunning(_ n: Int) -> String { "Background commands · \(n) running" }
    /// "1 background command running", "3 background commands running" (`BG_RUNNING_ONE`,
    /// `BG_RUNNING_MANY`).
    public static func running(_ n: Int) -> String {
        n == 1 ? "1 background command running" : "\(n) background commands running"
    }
    /// "42 lines", "1 line", "1,204 lines" (`LINES_N`, `LINES_ONE`).
    public static func lines(_ n: Int) -> String {
        n == 1 ? "1 line" : "\(TranscriptFormat.count(n)) lines"
    }
    /// "running · 3:12 · 42 lines" (`PROC_RUNNING`).
    public static func procRunning(time: String, lines: String) -> String {
        "running · \(time) · \(lines)"
    }
    /// "exited 0 · 1:12" (`PROC_EXITED`).
    public static func exited(time: String) -> String { "exited 0 · \(time)" }
    /// "exit code 1 · 0:07" (`PROC_FAILED`).
    public static func failed(code: Int, time: String) -> String { "exit code \(code) · \(time)" }
    /// "failed · 0:07": ended by a signal, with no code (`AGENT_FAILED`'s head).
    public static func failedNoCode(time: String) -> String { "failed · \(time)" }
    /// "started · b1" (`PROC_STARTED`); "background · b2" for a call the user moved there
    /// (`PROC_MOVED`).
    public static func started(_ id: String) -> String { "started · \(id)" }
    public static func moved(_ id: String) -> String { "background · \(id)" }
    /// "Started in the background · b1" (`STARTED_IN_BACKGROUND`).
    public static func startedInBackground(_ id: String) -> String {
        "Started in the background · \(id)"
    }
    /// The close dialog (`CLOSE_WITH_BG_ONE`, `CLOSE_WITH_BG_MANY`).
    public static func close(_ n: Int) -> String {
        n == 1
            ? "This session has 1 background command running. Closing it stops it."
            : "This session has \(n) background commands running. Closing it stops them."
    }
    /// The notice once stopped (`STOPPED_BG_ONE`, `STOPPED_BG_MANY`).
    public static func stoppedN(_ n: Int) -> String {
        n == 1 ? "Stopped 1 background command." : "Stopped \(n) background commands."
    }
}

/// What a command's row says (`low_view::procs::ProcWords`).
public struct ProcessRowWords: Hashable, Sendable {
    public var glyph: AgentGlyph
    /// Its label, or the command's first line when it has none.
    public var title: String
    /// The command under its label; `nil` when the title is the command.
    public var command: String?
    /// "running · 3:12 · 42 lines".
    public var state: String
    /// The accessible name: the title.
    public var name: String
    /// As spoken: "running, 3:12, 42 lines".
    public var value: String
}

/// What the user can do with a command (`low_view::procs::ProcAction`).
public enum ProcessAction: String, Hashable, Sendable {
    /// `Op.stopProcess`, without asking.
    case stop
    /// Its last lines (`session.process_output`), with Open log.
    case showOutput = "show_output"
    /// The transcript at the `bash` call that started it.
    case showInChat = "show_in_chat"
    case copyCommand = "copy_command"
    case openLog = "open_log"
    /// Every running one: on the section when two or more run.
    case stopAll = "stop_all"

    /// Its button's words.
    public var label: String {
        switch self {
        case .stop: ProcessWordsText.stop
        case .showOutput: ProcessWordsText.showOutput
        case .showInChat: AgentWordsText.showInChat
        case .copyCommand: ProcessWordsText.copyCommand
        case .openLog: AgentWordsText.openLog
        case .stopAll: ProcessWordsText.stopAll
        }
    }
}

/// The detail of the selected command (`low_view::procs::ProcDetail`).
public struct ProcessDetailWords: Hashable, Sendable {
    public var id: String
    public var glyph: AgentGlyph
    /// Its label, or the command's first line.
    public var title: String
    /// The whole command.
    public var command: String
    /// "Status", "running · 3:12 · 42 lines"; "Output", "42 lines · 3.1 KB".
    public var facts: [AgentDetailWords.Fact]
    /// For Open log.
    public var log: String?
    /// The `bash` cell that started it, for Show in chat.
    public var cell: Int?
    /// Its buttons in order.
    public var actions: [ProcessAction]
}

public enum ProcessWords {
    /// The section's row key.
    public static let sectionKey = "procs"
    /// What the result of a call the user moved to the background holds.
    static let movedMark = "[moved to the background as "

    /// `proc/b1`.
    public static func key(_ id: String) -> String { "proc/\(id)" }
    /// The command a row key names.
    public static func id(of key: String) -> String? {
        key.hasPrefix("proc/") ? String(key.dropFirst("proc/".count)) : nil
    }

    /// Running `ring_dot`, exited 0 `check`, failed `cross`, stopped `dash`.
    public static func glyph(_ p: ProcessView) -> AgentGlyph {
        switch p.state {
        case .running: .running
        case .exited: .done
        case .failed: .failed
        case .stopped, .unknown: .stopped
        }
    }

    /// How long it ran at `nowMs`: to its end, or to now while it runs.
    public static func ranMs(_ p: ProcessView, nowMs: Int) -> Int {
        let end = !p.running ? (p.endedMs ?? nowMs) : nowMs
        return max(0, end - p.startedMs)
    }

    /// "running · 3:12 · 42 lines", "exited 0 · 1:12", "exit code 1 · 0:07", "stopped",
    /// "stopped when the session closed".
    public static func state(_ p: ProcessView, nowMs: Int) -> String {
        let time = AgentFormat.clock(ms: ranMs(p, nowMs: nowMs))
        switch p.state {
        case .running:
            return ProcessWordsText.procRunning(time: time, lines: ProcessWordsText.lines(p.lines))
        case .exited: return ProcessWordsText.exited(time: time)
        case .failed:
            return p.exit.map { ProcessWordsText.failed(code: $0, time: time) }
                ?? ProcessWordsText.failedNoCode(time: time)
        case .stopped, .unknown:
            return p.why == .closed ? ProcessWordsText.stoppedClosed : ProcessWordsText.stopped
        }
    }

    /// A command's first line: a script of many lines shows its first and "…".
    static func oneLine(_ command: String) -> String {
        let c = command.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let nl = c.firstIndex(of: "\n") else { return c }
        let first = c[..<nl]
        let trimmed = first.replacingOccurrences(
            of: "\\s+$", with: "", options: .regularExpression)
        return "\(trimmed) …"
    }

    /// A command's row words at `nowMs`.
    public static func row(_ p: ProcessView, nowMs: Int) -> ProcessRowWords {
        let label = p.label?.trimmingCharacters(in: .whitespacesAndNewlines)
        let title: String
        let command: String?
        if let label, !label.isEmpty {
            title = label
            command = oneLine(p.command)
        } else {
            title = oneLine(p.command)
            command = nil
        }
        let state = state(p, nowMs: nowMs)
        return ProcessRowWords(
            glyph: glyph(p), title: title, command: command, state: state, name: title,
            value: state.replacingOccurrences(of: " · ", with: ", "))
    }

    /// How many still run.
    public static func running(_ ps: [ProcessView]) -> Int { ps.filter(\.running).count }

    /// "Background commands · 2 running", or "Background commands" when none runs.
    public static func sectionTitle(_ ps: [ProcessView]) -> String {
        let n = running(ps)
        return n == 0 ? ProcessWordsText.section : ProcessWordsText.sectionRunning(n)
    }

    /// The section's rows at `nowMs`: its title row (open unless closed), then a row for
    /// each command in order. None when the session has had none. `agentsBelow`: the
    /// sub-agents' turns follow, so its title row is not the last.
    public static func rows(
        _ ps: [ProcessView], open: AgentOpenRows, agentsBelow: Bool, nowMs: Int
    ) -> [AgentTreeRow] {
        guard !ps.isEmpty else { return [] }
        let isOpen = open.isOpen(sectionKey, default: true)
        let title = sectionTitle(ps)
        var out = [
            AgentTreeRow(
                key: sectionKey, kind: .section, depth: 0, glyph: nil, title: title, doing: "",
                meta: "", open: isOpen, last: !agentsBelow, rails: [], call: nil, step: nil,
                name: ProcessWordsText.section,
                value: title == ProcessWordsText.section
                    ? "" : ProcessWordsText.running(running(ps)))
        ]
        guard isOpen else { return out }
        for (i, p) in ps.enumerated() {
            let w = row(p, nowMs: nowMs)
            out.append(
                AgentTreeRow(
                    key: key(p.id), kind: .process, depth: 1, glyph: w.glyph, title: w.title,
                    doing: w.state, meta: p.id, open: nil, last: i == ps.count - 1, rails: [],
                    call: nil, step: nil, name: w.name, value: w.value, proc: p.id))
        }
        return out
    }

    /// The status line's words while some run; `nil` when none does.
    public static func status(_ running: Int) -> String? {
        running == 0 ? nil : ProcessWordsText.running(running)
    }

    /// What closing the session asks while some run; `nil`: close without asking. Its
    /// buttons are "Close and stop" and "Cancel".
    public static func close(_ running: Int) -> String? {
        running == 0 ? nil : ProcessWordsText.close(running)
    }

    /// The notice once they were stopped.
    public static func stopped(_ n: Int) -> String? {
        n == 0 ? nil : ProcessWordsText.stoppedN(n)
    }

    /// The `bash` call's result says the user moved it to the background.
    public static func moved(_ text: String) -> Bool { text.contains(movedMark) }

    /// The `bash` row's details once it started a background command.
    public static func tag(_ id: String, moved: Bool) -> String {
        moved ? ProcessWordsText.moved(id) : ProcessWordsText.started(id)
    }

    /// The start card's line.
    public static func card(_ id: String) -> String { ProcessWordsText.startedInBackground(id) }

    /// Stop while it runs, Show output, Show in chat when its call is in the transcript,
    /// Copy command, Open log when it has one.
    public static func actions(_ p: ProcessView, inChat: Bool) -> [ProcessAction] {
        var out: [ProcessAction] = []
        if p.running { out.append(.stop) }
        out.append(.showOutput)
        if inChat { out.append(.showInChat) }
        out.append(.copyCommand)
        if p.log != nil { out.append(.openLog) }
        return out
    }

    /// The section's own actions: Stop all when two or more run.
    public static func sectionActions(_ ps: [ProcessView]) -> [ProcessAction] {
        running(ps) >= 2 ? [.stopAll] : []
    }

    /// The detail of `p` at `nowMs`; `cell` is the `bash` cell that started it. `sandbox`
    /// is the session's own: a command outside it, in a session whose commands start inside
    /// it, says so after its status.
    public static func detail(
        _ p: ProcessView, cell: Int?, nowMs: Int, sandbox: SessionSandbox? = nil
    ) -> ProcessDetailWords {
        let w = row(p, nowMs: nowMs)
        let mark = SessionSandboxWords.outsideMark(sandbox, outside: !p.sandboxed)
        var facts = [
            AgentDetailWords.Fact(
                label: AgentWordsText.factStatus,
                value: SessionSandboxWords.withMark(w.state, mark))
        ]
        if p.running || p.lines > 0 {
            facts.append(
                .init(
                    label: ProcessWordsText.factOutput,
                    value: "\(ProcessWordsText.lines(p.lines)) · \(smallBytes(p.bytes))"))
        }
        return ProcessDetailWords(
            id: p.id, glyph: w.glyph, title: w.title,
            command: p.command.trimmingCharacters(in: .whitespacesAndNewlines), facts: facts,
            log: p.log, cell: cell, actions: actions(p, inChat: cell != nil))
    }

    /// "812 B", "3.1 KB", "4.2 MB" (units of 1,000).
    public static func smallBytes(_ n: Int) -> String {
        if n < 1000 { return "\(n) B" }
        if n < 1_000_000 { return String(format: "%.1f KB", Double(n) / 1e3) }
        return String(format: "%.1f MB", Double(n) / 1e6)
    }

    /// While one runs, the ms until the earliest clock next turns (at most 1000); `nil`:
    /// nothing moves, so nothing is scheduled.
    public static func nextTickMs(_ ps: [ProcessView], nowMs: Int) -> Int? {
        ps.filter(\.running).map { 1000 - max(0, nowMs - $0.startedMs) % 1000 }.min()
    }

    /// The last `max` lines of `text`, and how many came before them.
    public static func tail(_ text: String, max: Int) -> (text: String, hidden: Int) {
        var t = Substring(text)
        while t.hasSuffix("\n") { t = t.dropLast() }
        if t.isEmpty { return ("", 0) }
        let all = t.split(separator: "\n", omittingEmptySubsequences: false)
        let cut = Swift.max(0, all.count - max)
        return (all[cut...].joined(separator: "\n"), cut)
    }
}
