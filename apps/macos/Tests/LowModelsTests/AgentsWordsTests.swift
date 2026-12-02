import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The sub-agents' words and the Agents tab's tree (plan-parallel-agents 4.2 to 4.5), against
/// the cases `low_view::agents` meets (`tests/fixtures/ui/agents.json`), and the words
/// against `low_view::words` (`words.json`).
@Suite("Sub-agents' words and tree, as agents.json has them")
struct AgentsWordsTests {
    static func ui(_ name: String) throws -> [String: Any] {
        let url = Fixture.directory.deletingLastPathComponent().appendingPathComponent("ui/\(name)")
        let json = try JSONSerialization.jsonObject(with: Data(contentsOf: url))
        return try #require(json as? [String: Any])
    }

    static func decode<T: Decodable>(_ type: T.Type, _ value: Any) throws -> T {
        let data = try JSONSerialization.data(withJSONObject: value, options: .fragmentsAllowed)
        return try JSONDecoder().decode(T.self, from: data)
    }

    /// Compare as JSON values, so 1 and true, nil and NSNull read as the fixture writes them.
    static func same(_ a: Any, _ b: Any) throws -> Bool {
        let x = try JSONSerialization.data(
            withJSONObject: a, options: [.sortedKeys, .fragmentsAllowed])
        let y = try JSONSerialization.data(
            withJSONObject: b, options: [.sortedKeys, .fragmentsAllowed])
        return try JSONSerialization.jsonObject(with: x, options: .fragmentsAllowed) as? NSObject
            == JSONSerialization.jsonObject(with: y, options: .fragmentsAllowed) as? NSObject
    }

    @Test("the chip: tone, label, compact label and value, or none")
    func chip() throws {
        let cases = try #require(try Self.ui("agents.json")["chip"] as? [[String: Any]])
        #expect(cases.count >= 10)
        for c in cases {
            let counts = try Self.decode(AgentCounts.self, c["counts"]!)
            let got: Any =
                AgentWords.chip(counts, busy: c["busy"] as? Bool ?? false).map {
                    [
                        "tone": $0.tone.rawValue, "label": $0.label, "compact": $0.compact,
                        "value": $0.value,
                    ]
                } ?? NSNull()
            #expect(try Self.same(got, c["chip"]!), "\(c["name"] ?? "?"): \(got)")
        }
    }

    @Test("the status line: text and what follows it, or none")
    func status() throws {
        let cases = try #require(try Self.ui("agents.json")["status"] as? [[String: Any]])
        for c in cases {
            let counts = try Self.decode(AgentCounts.self, c["counts"]!)
            let got: Any =
                AgentWords.status(counts, step: c["step"] as? String).map {
                    ["text": $0.text, "detail": $0.detail]
                } ?? NSNull()
            #expect(try Self.same(got, c["words"]!), "\(c["name"] ?? "?"): \(got)")
        }
    }

    @Test("a node's glyph, line 2, time, transcript details and spoken value")
    func nodes() throws {
        let fixture = try Self.ui("agents.json")
        let now = try #require(fixture["now_ms"] as? Int)
        let cases = try #require(fixture["nodes"] as? [[String: Any]])
        #expect(cases.count >= 20)
        for c in cases {
            let node = try Self.decode(AgentView.self, c["node"]!)
            let w = AgentWords.node(node, nowMs: now)
            let got: [String: Any] = [
                "glyph": w.glyph.rawValue, "title": w.title, "doing": w.doing, "time": w.time,
                "row_details": w.rowDetails, "value": w.value,
            ]
            #expect(try Self.same(got, c["words"]!), "\(c["name"] ?? "?"): \(got)")
        }
    }

    /// A case's entries: its nodes with their steps.
    static func entries(_ c: [String: Any]) throws -> [AgentEntry] {
        let nodes = try decode([AgentView].self, c["nodes"]!)
        let steps = c["steps"] as? [String: Any] ?? [:]
        return try nodes.map { n in
            var e = AgentEntry(n)
            if let list = steps[n.call] {
                e.steps = try decode([AgentStep].self, list)
                e.trace = .live
            }
            return e
        }
    }

    @Test("two trees: turns newest first, the opened sub-agent's steps, the earlier row")
    func trees() throws {
        let fixture = try Self.ui("agents.json")
        let now = try #require(fixture["now_ms"] as? Int)
        let cases = try #require(fixture["trees"] as? [[String: Any]])
        #expect(cases.count >= 2)
        for c in cases {
            let open = AgentOpenRows(c["open"] as? [String: Bool] ?? [:])
            let rows = AgentTreeRows.rows(try Self.entries(c), open: open, nowMs: now)
            let got: [[String: Any]] = rows.map { r in
                [
                    "key": r.key, "kind": r.kind.rawValue, "depth": r.depth,
                    "glyph": r.glyph?.rawValue ?? NSNull(), "title": r.title, "doing": r.doing,
                    "meta": r.meta, "open": r.open ?? NSNull(), "last": r.last, "rails": r.rails,
                    "call": r.call ?? NSNull(), "step": r.step ?? NSNull(), "name": r.name,
                ]
            }
            let want = try #require(c["rows"] as? [Any])
            #expect(got.count == want.count, "\(c["name"] ?? "?")")
            for (g, w) in zip(got, want) {
                #expect(try Self.same(g, w), "\(c["name"] ?? "?"): \(g)")
            }
        }
    }

    @Test("the words are low_view's")
    func words() throws {
        let words = try #require(try Self.ui("words.json")["words"] as? [String: String])
        let pairs: [(String, String)] = [
            ("AGENTS", AgentWordsText.agents), ("AGENTS_SHOW", AgentWordsText.show),
            ("AGENTS_EMPTY", AgentWordsText.empty), ("AGENTS_EMPTY_LINE", AgentWordsText.emptyLine),
            ("AGENTS_OFF_MODEL", AgentWordsText.offModel),
            ("AGENTS_OFF_MODEL_LINE", AgentWordsText.offModelLine),
            ("AGENTS_OFF", AgentWordsText.off), ("AGENTS_OFF_LINE", AgentWordsText.offLine),
            ("AGENT_QUEUED", AgentWordsText.queued),
            ("AGENT_QUEUED_LONG", AgentWordsText.queuedLong),
            ("AGENT_WAITING", AgentWordsText.waiting), ("AGENT_RETRY", AgentWordsText.retry),
            ("AGENT_RETRY_LINE", AgentWordsText.retryLine), ("AGENT_MODEL", AgentWordsText.model),
            ("AGENT_THINKING", AgentWordsText.thinking), ("AGENT_WRITING", AgentWordsText.writing),
            ("AGENT_COMPACTING", AgentWordsText.compacting),
            ("AGENT_BASH_TURN", AgentWordsText.bashTurn), ("AGENT_STOPPED", AgentWordsText.stopped),
            ("LIMIT_TURN", AgentWordsText.limitTurn), ("LIMIT_USAGE", AgentWordsText.limitUsage),
            ("AGENT_LOG_GONE", AgentWordsText.logGone), ("TASK", AgentWordsText.task),
            ("REPORT", AgentWordsText.report), ("SO_FAR", AgentWordsText.soFar),
            ("IN_ALL", AgentWordsText.inAll), ("FACT_STATUS", AgentWordsText.factStatus),
            ("FACT_STOPPED_BY", AgentWordsText.factStoppedBy),
            ("FACT_STEPS", AgentWordsText.factSteps), ("FACT_INPUT", AgentWordsText.factInput),
            ("FACT_OUTPUT", AgentWordsText.factOutput), ("FACT_COST", AgentWordsText.factCost),
            ("REVIEW_IN_CHAT", AgentWordsText.reviewInChat),
            ("STOP_AGENT", AgentWordsText.stopAgent),
            ("SHOW_IN_CHAT", AgentWordsText.showInChat), ("OPEN_LOG", AgentWordsText.openLog),
            ("SHOW_IN_AGENTS", AgentWordsText.showInAgents),
            ("COPY_REPORT", AgentWordsText.copyReport),
            ("NEXT_REQUEST", AgentWordsText.nextRequest),
            ("SUB_AGENT_ONE", AgentWordsText.count(1)),
            ("SUB_AGENT_MANY", AgentWordsText.count(-9)),
            ("SUB_AGENT_TITLE", AgentWordsText.title("{task}")),
            ("SUB_AGENT_NAME", AgentWordsText.name("{task}")),
            ("AGENTS_WORKING_ONE", AgentWordsText.working(1)),
            ("TURN_N", AgentWordsText.turn(-9)), ("EARLIER_STEP", AgentWordsText.earlier(1)),
            ("EARLIER_STEPS", AgentWordsText.earlier(-9)),
            ("NEEDS_APPROVAL_FOR", AgentWordsText.needsApproval("{title}")),
            ("AGENT_STOPPED_SAID", AgentWordsText.stoppedSaid("{task}")),
            ("N_OF_M", AgentWordsText.nOfM("{n}", "{m}")),
            ("FACT_SUB_AGENT", AgentWordsText.factSubAgent),
            ("FACT_STEP", AgentWordsText.factStep), ("FACT_RESULT", AgentWordsText.factResult),
            ("STOPPED_BY_STEPS", AgentWordsText.stoppedBySteps),
            ("STOPPED_BY_TIME", AgentWordsText.stoppedByTime),
            ("STOPPED_BY_TOKENS", AgentWordsText.stoppedByTokens),
            ("STOPPED_BY_TURN_TOKENS", AgentWordsText.stoppedByTurnTokens),
            ("STOPPED_BY_TURN_TIME", AgentWordsText.stoppedByTurnTime),
            ("STOPPED_BY_TURN_COST", AgentWordsText.stoppedByTurnCost),
            ("STOPPED_BY_USER", AgentWordsText.stoppedByUser),
            ("STOPPED_BY_TURN", AgentWordsText.stoppedByTurn),
            ("AGENTS_OPEN_SETTINGS", AgentWordsText.openSettings),
        ]
        for (key, have) in pairs {
            let want = try #require(words[key], "\(key)")
            #expect(have.replacingOccurrences(of: "-9", with: "{n}") == want, "\(key)")
        }
    }

    @Test("a finished step's meta, single and batch; a task cell's report")
    func stepMeta() {
        let done = AgentView(
            call: "a", turn: 1, title: "A", status: .done, steps: 1, tokensIn: 4000,
            startedMs: 0, endedMs: 6000)
        #expect(AgentWords.stepMeta([done]) == "1 step · 4K tok · 0:06")
        var failed = done
        failed.status = .failed
        failed.endedMs = 48_000
        #expect(AgentWords.stepMeta([failed]) == "failed · 0:48")
        var stopped = done
        stopped.status = .stopped
        stopped.limit = .steps(25)
        stopped.endedMs = 72_000
        #expect(AgentWords.stepMeta([stopped]) == "stopped · step limit of 25 · 1:12")
        stopped.limit = .user
        #expect(AgentWords.stepMeta([stopped]) == "stopped · 1:12")
        var live = done
        live.status = .running
        #expect(AgentWords.stepMeta([live, done]) == nil)
        #expect(AgentWords.stepMeta([done, stopped]) == "1 done · 1 stopped · 1:12")
        let text = "glob src\nread a.rs\n\nIt is in a.rs:12.\nsub-agent log: /x/y.jsonl"
        #expect(AgentWords.report(text) == "It is in a.rs:12.")
        #expect(AgentWords.report("glob src\n", streaming: true) == nil)
        // No step: the empty line first.
        let noStep = "\nIt is in a.rs:12.\n\nsub-agent log: /x/y.jsonl"
        #expect(AgentWords.report(noStep) == "It is in a.rs:12.")
        // Read back from the session's log: the result alone, every paragraph of it.
        let readBack = "It is in a.rs:12.\n\nIt is flaky."
        #expect(AgentWords.report(readBack) == readBack)
    }

    @Test("the tree's keys: arrows move, → opens then goes in, ← closes then goes up")
    func keys() throws {
        let fixture = try Self.ui("agents.json")
        let c = try #require((fixture["trees"] as? [[String: Any]])?.first)
        let rows = AgentTreeRows.rows(
            try Self.entries(c), open: AgentOpenRows(["agent/toolu_02": true]),
            nowMs: fixture["now_ms"] as? Int ?? 0)
        #expect(AgentTreeRows.move(.down, from: nil, in: rows).select == "turn/6")
        #expect(AgentTreeRows.move(.end, from: "turn/6", in: rows).select == "turn/4")
        #expect(AgentTreeRows.move(.down, from: "turn/6", in: rows).select == "agent/toolu_01")
        #expect(AgentTreeRows.move(.right, from: "turn/4", in: rows).toggle == "turn/4")
        #expect(
            AgentTreeRows.move(.right, from: "agent/toolu_02", in: rows).select
                == "step/toolu_02/toolu_c1")
        #expect(
            AgentTreeRows.move(.left, from: "agent/toolu_02", in: rows).toggle == "agent/toolu_02")
        #expect(
            AgentTreeRows.move(.left, from: "step/toolu_02/toolu_c3", in: rows).select
                == "agent/toolu_02")
        #expect(AgentTreeRows.move(.left, from: "agent/toolu_01", in: rows).select == "turn/6")
        #expect(AgentTreeRows.move(.right, from: "agent/toolu_01", in: rows) == (nil, nil))
        #expect(AgentTreeRows.call(of: "step/toolu_02/toolu_c3") == "toolu_02")
        #expect(AgentTreeRows.call(of: "turn/6") == nil)
    }
}
