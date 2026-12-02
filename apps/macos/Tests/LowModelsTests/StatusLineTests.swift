import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

@MainActor
@Suite("Chat status line and context meter")
struct StatusLineTests {
    typealias Kit = DockTestKit

    static let edit = PendingView.approval(
        PendingView.Approval(id: 1, title: "edit src/parse.rs", kind: .edit, previewKind: .diff))
    static let ask = PendingView.ask(PendingView.Ask(id: 2, question: "Which tests?"))

    private func turn() -> TurnStats {
        var stats = TurnStats()
        stats.usage.input = 200
        stats.usage.cacheRead = 7900
        stats.usage.output = 412
        stats.wallMs = 42_000
        return stats
    }

    /// The table of 5.18: glyph, text, then the muted part, and whether Esc stops.
    @Test("the status line's text follows the table of 5.18 for each phase")
    func table() {
        var reading = ReadProgressInfo()
        reading.processed = 4100
        reading.total = 8100
        reading.tokPerS = 128
        let rows: [(ChatActivity, Double, ChatStatusGlyph?, String, String, Bool)] = [
            (
                .fresh, 0, nil, "",
                "Enter to send · Shift+Enter for a new line · / for commands · @ for files", false
            ),
            (
                .done(turn()), 0, nil, "",
                "Last turn 0:42 · input 8.1K · output 412 · 97 % cached", false
            ),
            (
                .loading(model: "bonsai-2.5-27b", needsMib: 8090, budgetMib: 10_854), 1, .spinner,
                "Loading bonsai-2.5-27b", " · needs 7.9 of 10.6 GB", true
            ),
            (
                .reading(reading), 5, .spinnerReading, "Reading 4.1K of 8.1K tok",
                " · 128 tok/s · about 31 s left", true
            ),
            (.waiting, 3.4, .spinner, "Waiting for the model", " · 0:03", true),
            (.thinking, 9, .spinner, "Thinking", " · 0:09", true),
            (.writing(tokPerS: 12.4), 12, .spinner, "Writing", " · 0:12 · 12.4 tok/s", true),
            (
                .tool("bash cargo test parser"), 3, .spinner, "Running cargo test parser",
                " · 0:03", true
            ),
            (.tool("read src/lib.rs"), 0, .spinner, "Running read src/lib.rs", " · 0:00", true),
            (
                .tool("web_search rust 2027 edition"), 2, .spinner, "Searching the web", " · 0:02",
                true
            ),
            (.approval, 42, .approval, "Waiting for your approval", " · just now", false),
            (.approval, 240, .approval, "Waiting for your approval", " · 4 min", false),
            (.approval, 3725, .approval, "Waiting for your approval", " · 1 h 2 min", false),
            (.question, 8, .question, "Waiting for your answer", "", false),
        ]
        for (activity, secs, glyph, text, detail, stops) in rows {
            let line = ChatStatusLine.of(activity, elapsed: secs)
            #expect(
                line == ChatStatusLine(glyph: glyph, text: text, detail: detail, stops: stops),
                "\(activity)")
        }
        #expect(
            ChatStatusLine.of(.reading(reading), elapsed: 5).spoken
                == "Reading 4.1K of 8.1K tok · 128 tok/s · about 31 s left")
        var unmeasured = reading
        unmeasured.tokPerS = 0
        #expect(ChatStatusLine.of(.reading(unmeasured), elapsed: 0).detail == "")
        #expect(
            ChatStatusLine.of(.loading(model: "m", needsMib: nil, budgetMib: nil), elapsed: 0)
                .detail
                == "")
    }

    @Test("the activity follows the session's status and what waits")
    func activity() {
        var status = Status(model: "local/m")
        #expect(ChatActivity.of(status, pending: []) == .fresh)
        status.lastTurn = turn()
        #expect(ChatActivity.of(status, pending: []) == .done(turn()))
        status.phase = .reading
        #expect(ChatActivity.of(status, pending: []) == .waiting)
        var progress = ReadProgressInfo()
        progress.processed = 10
        progress.total = 20
        status.reading = progress
        #expect(ChatActivity.of(status, pending: []) == .reading(progress))
        status.phase = .thinking
        #expect(ChatActivity.of(status, pending: []) == .thinking)
        status.phase = .writing
        #expect(ChatActivity.of(status, pending: []) == .writing(tokPerS: nil))
        status.phase = .tool
        status.phaseLabel = "bash ls"
        #expect(ChatActivity.of(status, pending: []) == .tool("bash ls"))
        status.phase = .waiting
        #expect(ChatActivity.of(status, pending: [Self.edit]) == .approval)
        #expect(ChatActivity.of(status, pending: [Self.ask]) == .question)
        status.server = ServerStatus(model: "bonsai-2.5-27b", port: 1, ctx: 2, ready: false)
        #expect(
            ChatActivity.of(status, pending: [])
                == .loading(model: "bonsai-2.5-27b", needsMib: nil, budgetMib: nil))
    }

    @Test("a recorded turn reads as 5.18 says, its time counted from phase_since")
    func fixture() async throws {
        let (host, model) = try await Kit.session("chat_basic", "20261127-0915-k3f9aq")
        let status = model.status
        let since = { status.phaseSince }
        // Idle, the last turn's totals not known (a resumed session): the keys.
        #expect(!status.ticks)
        #expect(
            status.line(at: since())?.detail
                == "Enter to send · Shift+Enter for a new line · / for commands · @ for files")
        host.clearCalls()
        try await model.composer.send("Show me how to parse a number.")
        await host.settle()
        // Idle after the turn: no glyph, no time, the turn's totals.
        let line = try #require(status.line(at: since().addingTimeInterval(5)))
        #expect(line.glyph == nil && !status.ticks)
        #expect(line.detail == "Last turn 0:05 · input 6.1K · output 220 · 97 % cached")
        // Local speeds on the right, and the meter.
        #expect(status.isLocal)
        #expect(status.rates == "input 400 tok/s · output 47 tok/s")
        #expect(status.meter?.state == .ok)

        // Mid-turn: waiting for approval, the time counting.
        let (toolsHost, tools) = try await Kit.session(
            "chat_tools_approval", "20261127-0931-r7c2xd")
        try await tools.composer.send(
            "The test number_accepts_leading_zeros fails in @src/parse.rs. Fix it.")
        await toolsHost.settle()
        #expect(tools.status.ticks)
        let waiting = try #require(
            tools.status.line(at: tools.status.phaseSince.addingTimeInterval(42.6)))
        #expect(waiting.glyph == .approval)
        #expect(waiting.spoken == "Waiting for your approval · just now")
        #expect(tools.status.tickSeconds == 60)
        #expect(!waiting.stops)
        #expect(tools.status.meter?.label == "2.6K / 32.8K · re-read ~6 s")
    }

    /// Bug 5 of the design pass: "62:46:42 this turn". The time is the phase's, on the
    /// environment's clock, in words that change once a minute.
    @Test("the status line reads \"Waiting for your approval · 4 min\" from the phase start")
    func waitedFromThePhase() {
        let now = Date(timeIntervalSince1970: 1_795_773_600)
        let model = StatusModel(session: Kit.id, client: FakeHost(), env: .testing(now: now))
        let since = Int(now.timeIntervalSince1970 * 1000) - 4 * 60_000 - 5000
        model.reset(
            Kit.state(
                Status(busy: true, phase: .waiting, phaseSinceMs: since, model: "local/m"),
                pending: [Self.edit]))
        #expect(model.now == now)
        #expect(model.line()?.spoken == "Waiting for your approval · 4 min")
        #expect(model.ticks && model.tickSeconds == 60)
        // Another phase starts the count again, and counts seconds.
        let tool = Int(now.timeIntervalSince1970 * 1000) - 12_000
        model.apply(
            Kit.update(
                1,
                status: Status(
                    busy: true, phase: .tool, phaseLabel: "bash ls", phaseSinceMs: tool,
                    model: "local/m"), pending: []))
        #expect(model.line()?.spoken == "Running ls · 0:12")
        #expect(model.tickSeconds == 1)
        #expect(StatusFormat.waited(59.9) == "just now")
        #expect(StatusFormat.waited(60) == "1 min")
        #expect(StatusFormat.waited(3599) == "59 min")
        #expect(StatusFormat.waited(226_002) == "62 h 46 min")
    }

    @Test("Esc stops only while a turn runs")
    func stops() {
        let model = StatusModel(session: Kit.id, client: FakeHost(), env: .testing())
        model.reset(Kit.state(Status(busy: true, phase: .thinking, model: "local/m")))
        #expect(model.line(at: Date())?.stops == true)
        // The summary of a compaction streams with no turn running.
        model.apply(Kit.update(1, status: Status(busy: false, phase: .writing, model: "local/m")))
        #expect(model.line(at: Date())?.stops == false)
        #expect(model.ticks)
    }

    private func context(_ used: Int) -> ContextMeter {
        var m = ContextMeter()
        m.window = 64_000
        m.used = used
        m.reservedOutput = 8000
        m.free = 64_000 - used - 8000
        m.readTps = 118
        m.fullRereadSecs = 150
        m.warnAt = 44_800
        m.compactAt = 57_600
        return m
    }

    /// The meter table of 5.18, and the change of state at `warn_at` and `compact_at`.
    @Test("the meter's state and label change at warn_at and compact_at")
    func meter() {
        for (used, auto, state, label) in [
            (18_200, true, ContextMeterState.ok, "18.2K / 64K · re-read ~2.5 min"),
            (44_799, true, .ok, "44.8K / 64K · re-read ~2.5 min"),
            (44_800, true, .warning, "44.8K / 64K · compacts at 57.6K"),
            (46_100, true, .warning, "46.1K / 64K · compacts at 57.6K"),
            (57_599, true, .warning, "57.6K / 64K · compacts at 57.6K"),
            (57_600, true, .critical, "57.6K / 64K · compacting next turn"),
            (58_200, true, .critical, "58.2K / 64K · compacting next turn"),
            (58_200, false, .critical, "58.2K / 64K · compact now"),
        ] {
            let m = ContextMeterReading.of(context(used), local: true, autoCompact: auto)
            #expect(m.state == state && m.label == label, "\(used)")
        }
        let m = ContextMeterReading.of(context(18_200), local: true, autoCompact: true)
        #expect(
            m.spoken == "28 percent used, 18.2K of 64K tokens, re-reading takes about 2.5 minutes")
        #expect(abs(m.fill - 18_200.0 / 64_000.0) < 1e-9)
        #expect(m.warnMark == 0.7 && m.compactMark == 0.9)
        // A cloud model, or a local one of unknown speed, does not state the re-read.
        #expect(
            ContextMeterReading.of(context(18_200), local: false, autoCompact: true).label
                == "18.2K / 64K")
        var unknown = context(18_200)
        unknown.readTps = 0
        #expect(
            ContextMeterReading.of(unknown, local: true, autoCompact: true).label == "18.2K / 64K")
        let empty = ContextMeterReading.of(ContextMeter(), local: true, autoCompact: true)
        #expect(empty.state == .ok && empty.fill == 0 && empty.warnMark == nil)
        #expect(empty.label == "0 / 0")
        // The counts alone, which the meter keeps when the line is short of room.
        let warn = ContextMeterReading.of(context(50_000), local: false, autoCompact: true)
        #expect(warn.label.hasPrefix(warn.short + " · ") && warn.short == "50K / 64K")
        // The model follows `auto_compact`.
        let model = StatusModel(session: Kit.id, client: FakeHost(), env: .testing())
        model.reset(Kit.state(Status(model: "local/m", meter: context(58_200))))
        #expect(model.meter?.label == "58.2K / 64K · compacting next turn")
        model.autoCompact = false
        #expect(model.meter?.label == "58.2K / 64K · compact now")
    }

    @Test("the context popover lists the categories, largest first, and the facts")
    func popover() {
        var m = context(18_200)
        m.by.toolResults = 9100
        m.by.assistant = 3900
        m.by.tools = 2200
        m.by.system = 1600
        m.by.memory = 900
        m.by.user = 500
        m.cachedPrefix = 17_900
        m.epoch = 2
        let local = ContextSummary.of(m, local: true)
        #expect(local.epoch == "epoch 2")
        #expect(local.total == "18.2K of 64K tokens · 28 %")
        #expect(
            local.rows.map(\.name) == [
                "Tool results", "Replies", "Tool definitions", "System prompt",
                "Memory and summary",
                "Your messages",
            ])
        #expect(local.rows.first?.share == 1)
        #expect(
            local.facts == [
                "Cached on the server 17.9K · reads 118 tok/s",
                "Re-reading everything: about 2.5 min",
                "45.8K free, 8K of it kept for the reply",
            ])
        #expect(local.compactQuestion.hasSuffix("about 2.5 min; after compacting it takes less."))
        let cloud = ContextSummary.of(m, local: false)
        #expect(
            cloud.facts == [
                "Cached on the server 17.9K", "45.8K free, 8K of it kept for the reply",
            ])
        #expect(
            cloud.compactQuestion
                == "Compact the conversation? LOW writes a summary and carries on from it.")
    }

    @Test("a cloud model's cost is on the right; compact asks the engine")
    func cloud() async throws {
        let host = FakeHost()
        host.reply(RPC.SessionOp.self, with: Empty())
        let model = StatusModel(session: Kit.id, client: host, env: .testing())
        var status = Status(model: "anthropic/claude-sonnet-5")
        status.stats.costUsd = 0.042
        model.reset(Kit.state(status))
        #expect(!model.isLocal)
        #expect(model.rates == "$0.042")
        try await model.compact()
        #expect(
            Kit.ops(host) == [
                try Kit.json(#"{"type":"command","data":{"command":{"type":"compact"}}}"#)
            ])
    }

    @Test("the status line shows the composer's hint")
    func hintInStatusLine() async throws {
        let (_, model) = try await Kit.session("composer", "20261127-0915-k3f9aq")
        #expect(model.status.hint == nil)
        Kit.type("# always run cargo fmt", into: model.composer)
        #expect(model.status.hint == "Enter saves this line to LOW.md")
        model.composer.dragging([model.composer.cwd + "/src/lexer.rs"])
        #expect(model.status.hint == "Drop to mention 1 file")
        model.composer.dragging(["/Users/demo/Desktop/report.pdf"])
        #expect(model.status.hint == "Drop to attach 1 file")
        model.composer.dragging(nil)
    }

    /// The rows of plan-parallel-agents 4.5: the sub-agents in place of the tool.
    @Test("while sub-agents are live the line counts them (4.5)")
    func agents() {
        let rows: [(AgentCounts, String?, Double, ChatStatusGlyph, String, String, Bool)] = [
            (AgentCounts(working: 3), nil, 42, .spinner, "3 sub-agents working", " · 0:42", true),
            (
                AgentCounts(working: 4, queued: 2), nil, 42, .spinner, "4 sub-agents working",
                " · 2 queued · 0:42", true
            ),
            (
                AgentCounts(working: 2, retrying: 2), nil, 65, .spinner, "2 sub-agents working",
                " · 2 waiting to retry · 1:05", true
            ),
            (
                AgentCounts(retrying: 3), nil, 8, .spinner, "3 sub-agents waiting to retry",
                " · 0:08", true
            ),
            (
                AgentCounts(working: 1), "grep parse src", 12, .spinner, "1 sub-agent working",
                " · grep parse src · 0:12", true
            ),
            (
                AgentCounts(working: 3, waiting: 1), nil, 42, .approval, "3 sub-agents working",
                " · 1 waiting for you", false
            ),
            (
                AgentCounts(waiting: 2), nil, 240, .approval, "2 sub-agents waiting for you",
                " · 4 min", false
            ),
            (
                AgentCounts(waiting: 1), nil, 240, .approval, "Waiting for your approval",
                " · 4 min", false
            ),
        ]
        for (counts, step, secs, glyph, text, detail, stops) in rows {
            let line = ChatStatusLine.of(.agents(counts, step: step), elapsed: secs)
            #expect(
                line == ChatStatusLine(glyph: glyph, text: text, detail: detail, stops: stops),
                "\(counts)")
        }
        // Chosen over the tool and the approval while one is live.
        var status = Status(busy: true, phase: .tool, model: "anthropic/m")
        let live = AgentCounts(working: 2)
        #expect(ChatActivity.of(status, pending: [], agents: live) == .agents(live, step: nil))
        #expect(ChatActivity.of(status, pending: [], agents: AgentCounts(done: 2)) == .tool(""))
        status.phase = .thinking
        #expect(ChatActivity.of(status, pending: [], agents: live) == .thinking)
        // Its clock ticks every second; while someone waits, only a lone wait counts minutes.
        #expect(ChatActivity.agents(live, step: nil).showsClock)
        #expect(!ChatActivity.agents(AgentCounts(working: 1, waiting: 1), step: nil).showsClock)
        #expect(ChatActivity.agents(AgentCounts(waiting: 1), step: nil).tickSeconds == 60)
    }
}
