import Foundation
import LowProtocol

/// A `LowClient` without a host process: a table of handlers, a record of every call, and
/// `emit(_:)` for events. Model tests and `LowApp --demo` run on it.
///
/// Params and results make a JSON round trip, as they would on the wire, so a handler that
/// returns the wrong type fails like a real host would.
///
/// `session.visible` answers `{}` until a test scripts it: every session is taken as
/// attached, so parking and showing one work on a fixture that never records them.
public final class FakeHost: LowClient, @unchecked Sendable {
    /// Receives the params as JSON and returns the result as JSON. Throw `RPCError` to
    /// answer with an error.
    public typealias Handler = @Sendable (JSONValue) async throws -> JSONValue

    public struct Call: Sendable, Equatable {
        public let method: String
        public let params: JSONValue

        public init(method: String, params: JSONValue) {
            self.method = method
            self.params = params
        }
    }

    private let lock = NSLock()
    private var handlers: [String: Handler] = [:]
    private var deliver: (@MainActor @Sendable ([HostEvent]) -> Void)?
    private var early: [HostEvent] = []
    private var recorded: [Call] = []
    /// Batches handed to the main queue and not delivered yet.
    private var inFlight = 0
    /// Scripted work still running (see `run(_:)`).
    private var working = 0

    public init() {
        reply(RPC.SessionVisible.self, with: Empty())
    }

    // MARK: Scripting

    public func on(_ method: String, _ handler: @escaping Handler) {
        lock.withLock { handlers[method] = handler }
    }

    public func on<M: RPCMethod>(
        _ method: M.Type, _ handler: @escaping @Sendable (M.Params) async throws -> M.Result
    ) {
        on(M.name) { params in
            try JSONValue(encoding: try await handler(try params.decode(M.Params.self)))
        }
    }

    /// Always answer `method` with `result`.
    public func reply<M: RPCMethod>(_ method: M.Type, with result: M.Result) {
        on(M.name) { _ in try JSONValue(encoding: result) }
    }

    /// The one built-in profile, as `profiles.list` lists it before any of the user's.
    public static let builtinProfiles: [ProfileInfo] = [
        ProfileInfo(
            id: "low", name: "LOW",
            about: "Code, documents, data and research, in the user's folder", builtin: true)
    ]

    /// Answer the general harness's lists as a host would: `profiles.list` with
    /// `profiles`, `skills.list` with `skills`, and `projects.scratch` with a new scratch
    /// project each time.
    public func replyHarness(
        profiles: [ProfileInfo] = FakeHost.builtinProfiles, skills: [SkillInfo] = []
    ) {
        reply(RPC.ProfilesList.self, with: ProfileList(profiles: profiles, default: "low"))
        reply(RPC.SkillsList.self, with: SkillList(skills: skills))
        let count = ScratchCount()
        on(RPC.ProjectsScratch.self) { _ in
            let n = count.next()
            return Project(
                id: ProjectID(rawValue: "scratch-\(n)"), path: "/scratch/\(n)",
                name: "Scratch \(n)", lastOpened: 0, trusted: true, scratch: true)
        }
    }

    /// The files of `attach.jsonl`: a PDF and a pasted image, as `attach.stage` answers them.
    public static let demoFiles: [StagedFile] = [
        StagedFile(
            blob: String(repeating: "9f2c", count: 16), name: "report.pdf",
            mediaType: "application/pdf", kind: .pdf, bytes: 1_843_200,
            facts: FileFacts(pages: 120, textLayer: true, textBytes: 318_800)),
        StagedFile(
            blob: String(repeating: "41aa", count: 16), name: "Pasted image",
            mediaType: "image/png", kind: .image, bytes: 412_300,
            facts: FileFacts(width: 3840, height: 2160)),
    ]

    /// Answer the `attach.*` methods as `attach.jsonl` does. `attach.stage` gives each file
    /// asked for one of `files` in turn, under the name asked or the path's own, and
    /// refuses a video as the host would; `attach.plan` answers each blob's plan from
    /// `plans` (a plain "as it is" plan when it has none) and their total; the rest answer
    /// the fixture's values.
    public func replyAttach(
        files: [StagedFile] = FakeHost.demoFiles, plans: [String: FilePlan] = [:]
    ) {
        on(RPC.AttachStage.self) { params in
            let outcomes = params.files.enumerated().map { i, f -> StageOutcome in
                let name = f.name ?? URL(fileURLWithPath: f.path).lastPathComponent
                let ext = URL(fileURLWithPath: f.path).pathExtension.lowercased()
                if ["mp4", "mov", "m4v"].contains(ext) {
                    return StageOutcome(
                        token: f.token,
                        refused: "\(name) is a video. LOW does not read audio or video.")
                }
                var file = files[i % max(files.count, 1)]
                file.name = name
                return StageOutcome(token: f.token, file: file)
            }
            return Staged(files: outcomes)
        }
        on(RPC.AttachAgain.self) { params in
            guard let file = files.first(where: { $0.blob == params.blob }) else {
                throw RPCError(.badParams, "The file is no longer on this computer.")
            }
            return file
        }
        on(RPC.AttachPlan.self) { params in
            let out = params.files.map { send -> FilePlan in
                if let plan = plans[send.blob] { return plan }
                let file = files.first { $0.blob == send.blob }
                return FilePlan(
                    sent: .native, tokens: 1_600, bytes: file?.bytes ?? 0,
                    facts: file?.name ?? "", level: .info)
            }
            let tokens = out.reduce(0) { $0 + $1.tokens }
            let fits = !out.contains { $0.level != .info }
            return AttachPlanned(
                plans: out,
                total: FileTotal(
                    files: out.count, tokens: tokens, bytes: out.reduce(0) { $0 + $1.bytes },
                    line: "\(out.count) \(out.count == 1 ? "file" : "files")", fits: fits))
        }
        on(RPC.AttachPreview.self) { params in
            PathResult(path: "/tmp/low-preview/\(params.blob)/\(params.name)")
        }
        on(RPC.AttachText.self) { params in
            let from = params.pages?.first ?? params.lines?.first ?? 1
            let to = params.pages?.last ?? params.lines?.last ?? from
            return AttachTextPart(
                text: "3. Findings\nThe retry step cut failed uploads by a third…", from: from,
                to: to, of: 120)
        }
        on(RPC.AttachPage.self) { params in
            PathResult(path: "/tmp/low-preview/\(params.blob)/page-\(params.page).jpg")
        }
        reply(RPC.AttachRemove.self, with: Empty())
        reply(
            RPC.AttachUsageQuery.self,
            with: AttachUsage(
                files: 37, bytes: 224_395_264, unusedFiles: 12, unusedBytes: 83_886_080))
        reply(RPC.AttachSweep.self, with: AttachSwept(removed: 12, bytes: 83_886_080))
    }

    /// Answer `attach.stage` with a fixture's recorded outcomes, in order, under the tokens
    /// the request gives: tokens are the app's own and differ from run to run.
    public func replyStage(from fixture: Fixture) {
        let request = fixture.lines.first { $0.isRequest && $0.method == "attach.stage" }
        guard let id = request?.id,
            let reply = fixture.lines.first(where: { $0.isReply && $0.id == id }),
            let recorded = try? reply.message["result"]?.decode(Staged.self).files
        else { return }
        on(RPC.AttachStage.self) { params in
            Staged(
                files: params.files.enumerated().map { i, f in
                    let r = recorded[i % max(recorded.count, 1)]
                    return StageOutcome(token: f.token, file: r.file, refused: r.refused)
                })
        }
    }

    /// Answer `usage.summary` from `summary` for the range each query asks (bug 16): the
    /// query's own `from` and `to`, else its range ending on the summary's last day (Today
    /// 1 day, Week 7, Month 30, Year 365, All the summary's own span). The answer carries
    /// those dates and a day point for every day of them: the summary's where it has one,
    /// else an empty one. The totals and rows stay the summary's.
    public func replyUsage(_ summary: UsageSummary) {
        on(RPC.UsageSummary.self) { query in
            FakeHost.usage(summary, for: query)
        }
    }

    /// `summary` as an answer to `query` (see `replyUsage`).
    public nonisolated static func usage(_ summary: UsageSummary, for query: UsageQuery)
        -> UsageSummary
    {
        guard let last = UsageDays.number(summary.to) else { return summary }
        let span: Int? =
            switch query.range {
            case .day: 1
            case .week: 7
            case .month: 30
            case .year: 365
            case .all, .unknown, nil: nil
            }
        let from =
            query.from.flatMap(UsageDays.number)
            ?? span.map { last - $0 + 1 } ?? UsageDays.number(summary.from) ?? last
        let to = query.to.flatMap(UsageDays.number) ?? last
        guard from <= to else { return summary }
        var out = summary
        out.from = UsageDays.day(from)
        out.to = UsageDays.day(to)
        if summary.seriesUnit == .day {
            let byKey = Dictionary(
                summary.series.map { ($0.key, $0) }, uniquingKeysWith: { a, _ in a })
            out.series = (from...to).map { n in
                let key = UsageDays.day(n)
                return byKey[key] ?? UsagePoint(key: key)
            }
        }
        return out
    }

    /// A report as `app.diagnostics` sends it from a host run with `--mock`: `low doctor`'s
    /// headings, no llama-server, no key.
    public static let diagnosticsReport = """
        low 0.1.0

        System
          OS            macOS 27.0.1 (aarch64)
          CPU           Apple M5 · 10 threads

        Paths
          config        ~/.config/low/config.toml

        Local models (llama.cpp)
          llama-server  not found

        """

    /// Answer `app.diagnostics` ("Copy diagnostics") with `text`.
    public func replyDiagnostics(_ text: String = FakeHost.diagnosticsReport) {
        reply(RPC.AppDiagnostics.self, with: Diagnostics(text: text))
    }

    /// Answer the `permissions.*` methods as a host would: `allow_all_info` says `info`,
    /// with `acked` set for a project by `ack_allow_all` and cleared everywhere by
    /// `forget_acks`.
    public func replyAllowAll(_ info: AllowAllInfo = AllowAllInfo()) {
        let acked = AckedProjects()
        on(RPC.PermissionsAllowAllInfo.self) { p in
            var answer = info
            answer.acked = info.acked || acked.contains(p.project)
            return answer
        }
        on(RPC.PermissionsAckAllowAll.self) { p in
            acked.insert(p.project)
            return Empty()
        }
        on(RPC.PermissionsForgetAcks.self) { _ in
            acked.removeAll()
            return Empty()
        }
    }

    /// Answer `session.agent_attach` for `nodes` (the demo's batch) as the host answers for
    /// finished sub-agents read from their logs: each one's conversation of a dozen cells
    /// (`agentConversation`) under its own session id, the node's or one made from its call,
    /// not live, its last `window` cells. A call that is none of them is `bad_params`.
    /// `session.detach` of those ids answers `{}`; any other goes to the handler there was.
    public func replyAgentAttach(_ nodes: [AgentView]) {
        on(RPC.SessionAgentAttach.self) { params in
            guard let node = nodes.first(where: { $0.call == params.call }) else {
                throw RPCError(
                    .badParams,
                    "session.agent_attach: \(params.call) is no sub-agent of this session")
            }
            var state = FakeHost.agentConversation(node)
            state.cells = Array(state.cells.suffix(max(0, params.window)))
            return AgentAttached(call: node.call, session: state.id, live: false, state: state)
        }
        let views = Set(nodes.map(FakeHost.agentSession).map(\.rawValue))
        let before = lock.withLock { handlers[RPC.SessionDetach.name] }
        on(RPC.SessionDetach.name) { params in
            if let id = params["id"]?.stringValue, views.contains(id) { return [:] }
            guard let before else {
                throw RPCError(.unsupported, "FakeHost has no reply for `session.detach`")
            }
            return try await before(params)
        }
    }

    /// A sub-agent's own session id: its node's, or one made from its call.
    public static func agentSession(_ node: AgentView) -> SessionID {
        node.session ?? SessionID("agent-\(node.call)")
    }

    /// A finished sub-agent's conversation of a dozen cells, as its log reads back: its task
    /// as the first user cell, then its reasoning, its words and its tools, and its report.
    public static func agentConversation(
        _ node: AgentView, cwd: String = "/Users/demo/code/parsekit"
    )
        -> SessionState
    {
        func text(_ i: Int, _ kind: CellKind, _ text: String) -> Cell {
            Cell(index: i, version: i + 1, kind: kind, text: text, textLen: text.count)
        }
        func said(_ i: Int, _ words: String) -> Cell {
            Cell(
                index: i, version: i + 1, kind: .assistant, textLen: words.count,
                blocks: [Block(.paragraph, [Span(words)])])
        }
        func tool(_ i: Int, _ title: String, _ output: String, _ detail: String, ms: Int) -> Cell {
            Cell(
                index: i, version: i + 1, kind: .tool, title: title, text: output,
                textLen: output.count,
                summary: ToolSummary(
                    ok: true, title: title, detail: detail, tokens: output.count / 4,
                    elapsedMs: ms))
        }
        let task =
            (node.title.hasSuffix(".") ? node.title : node.title + ".")
            + " Name each file and line."
        let cells = [
            Cell(index: 0, version: 1, kind: .user, text: task, textLen: task.count, item: 1),
            said(1, "I'll search the lexer first, then read what the tests expect."),
            tool(
                2, "grep Token:: src",
                "src/lexer.rs:88:        Token::Number(n)\nsrc/lexer.rs:112:       Token::Ident(s)\n",
                "12 matches", ms: 30),
            tool(
                3, "read src/lexer.rs:80-120",
                "    80\tpub fn next_token(&mut self) -> Option<Token> {\n    81\t        self.skip_space();\n",
                "41 lines", ms: 20),
            text(4, .thinking, "Two places build tokens. The tests will say which path they take."),
            tool(5, "glob tests/**/*.rs", "tests/lexer.rs\ntests/number.rs\n", "2 files", ms: 10),
            tool(
                6, "read tests/lexer.rs:1-60",
                "     1\tuse parsekit::lexer::{Lexer, Token};\n     3\t#[test]\n", "60 lines",
                ms: 20),
            said(
                7, "The tests build numbers through `Lexer::next_token`. Running them to be sure."),
            tool(
                8, "bash cargo test lexer",
                "running 14 tests\ntest numbers_lex_as_one_token ... ok\ntest result: ok. 14 passed\n",
                "exit 0", ms: 4_200),
            text(9, .thinking, "All pass, so the number path is the one the parser uses."),
            tool(
                10, "grep leading_zero src", "src/lexer.rs:96:    if leading_zero(&digits) {\n",
                "1 match", ms: 20),
            said(
                11,
                "Tokens are made in two places: `Lexer::next_token` (src/lexer.rs:88) for numbers "
                    + "and `Lexer::ident` (src/lexer.rs:112) for names."),
        ]
        return SessionState(
            id: agentSession(node), cwd: cwd, totalCells: cells.count, cells: cells,
            status: Status(model: "anthropic/claude-sonnet"))
    }

    /// Always answer `method` with an error.
    public func fail(
        _ method: String, _ kind: ErrorKind, _ message: String, data: ErrorData? = nil
    ) {
        on(method) { _ in throw RPCError(kind, message, data: data) }
    }

    // MARK: Inspection

    /// Every call so far, in order.
    public var calls: [Call] { lock.withLock { recorded } }

    /// The params of every call to `method`, in order.
    public func params(of method: String) -> [JSONValue] {
        calls.filter { $0.method == method }.map(\.params)
    }

    public func clearCalls() {
        lock.withLock { recorded.removeAll() }
    }

    // MARK: Events

    /// Deliver events as the real transport does: in order, one main-queue hop per batch.
    /// Events emitted before `start(deliver:)` wait for it.
    public func emit(_ events: [HostEvent]) {
        guard !events.isEmpty else { return }
        let target = lock.withLock { () -> (@MainActor @Sendable ([HostEvent]) -> Void)? in
            guard let deliver else {
                early.append(contentsOf: events)
                return nil
            }
            inFlight += 1
            return deliver
        }
        guard let target else { return }
        DispatchQueue.main.async {
            MainActor.assumeIsolated { target(events) }
            self.lock.withLock { self.inFlight -= 1 }
        }
    }

    public func emit(_ event: HostEvent) {
        emit([event])
    }

    /// Run scripted work that emits later (a fixture's streaming), counted by `settle()`.
    public func run(_ work: @escaping @Sendable () async -> Void) {
        lock.withLock { working += 1 }
        Task {
            await work()
            self.lock.withLock { self.working -= 1 }
        }
    }

    /// Wait until scripted work has finished and every emitted event was delivered.
    public func settle() async {
        while lock.withLock({ inFlight > 0 || working > 0 }) {
            try? await Task.sleep(for: .milliseconds(1))
        }
    }

    // MARK: LowClient

    public func call<P: Encodable & Sendable, R: Decodable & Sendable>(
        _ method: String, _ params: P, as: R.Type, timeout: Duration
    ) async throws -> R {
        let json: JSONValue
        do {
            json = try JSONValue(encoding: params)
        } catch {
            throw LowError.encoding("\(error)")
        }
        let handler = lock.withLock { () -> Handler? in
            recorded.append(Call(method: method, params: json))
            return handlers[method]
        }
        guard let handler else {
            throw LowError.rpc(RPCError(.unsupported, "FakeHost has no reply for `\(method)`"))
        }
        let result = try await Self.answer(method, json, handler, timeout)
        do {
            return try result.decode(R.self)
        } catch {
            throw LowError.badReply(method: method, detail: "\(error)")
        }
    }

    public func start(deliver: @escaping @MainActor @Sendable ([HostEvent]) -> Void) {
        let waiting = lock.withLock { () -> [HostEvent] in
            self.deliver = deliver
            defer { early.removeAll() }
            return early
        }
        emit(waiting)
    }

    private static func answer(
        _ method: String, _ params: JSONValue, _ handler: @escaping Handler, _ timeout: Duration
    ) async throws -> JSONValue {
        do {
            return try await withThrowingTaskGroup(of: JSONValue?.self) { group in
                group.addTask { try await handler(params) }
                group.addTask {
                    try await Task.sleep(for: timeout)
                    return nil
                }
                defer { group.cancelAll() }
                guard let first = try await group.next(), let result = first else {
                    throw LowError.timeout(method: method, after: timeout)
                }
                return result
            }
        } catch let e as RPCError {
            throw LowError.rpc(e)
        } catch let e as LowError {
            throw e
        } catch {
            throw LowError.rpc(RPCError(.badParams, "\(method): \(error)"))
        }
    }
}

/// The projects `replyAllowAll` has seen confirmed.
private final class AckedProjects: @unchecked Sendable {
    private let lock = NSLock()
    private var projects: Set<ProjectID> = []

    func contains(_ id: ProjectID) -> Bool { lock.withLock { projects.contains(id) } }
    func insert(_ id: ProjectID) { _ = lock.withLock { projects.insert(id) } }
    func removeAll() { lock.withLock { projects.removeAll() } }
}

/// Numbers the scratch projects `replyHarness` makes.
private final class ScratchCount: @unchecked Sendable {
    private let lock = NSLock()
    private var n = 0

    func next() -> Int {
        lock.withLock {
            n += 1; return n
        }
    }
}

/// Days as numbers for the fake host's ranges: `2026-11-29` and back, in UTC.
enum UsageDays {
    private static let calendar: Calendar = {
        var c = Calendar(identifier: .gregorian)
        c.timeZone = TimeZone(identifier: "UTC")!
        return c
    }()

    /// Days since 1970-01-01.
    static func number(_ day: String) -> Int? {
        let parts = day.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3,
            let date = calendar.date(
                from: DateComponents(year: parts[0], month: parts[1], day: parts[2]))
        else { return nil }
        return Int((date.timeIntervalSince1970 / 86_400).rounded(.down))
    }

    /// `YYYY-MM-DD` of a day number.
    static func day(_ n: Int) -> String {
        let date = Date(timeIntervalSince1970: TimeInterval(n) * 86_400)
        let c = calendar.dateComponents([.year, .month, .day], from: date)
        return String(format: "%04d-%02d-%02d", c.year ?? 1970, c.month ?? 1, c.day ?? 1)
    }
}
