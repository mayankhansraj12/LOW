import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The transcript's titled steps (5.20), against the cases both apps meet
/// (`tests/fixtures/ui/steps.json`, written by `low_view::group`'s `steps_json` test).
@Suite("Titled steps, as steps.json has them (5.20)")
struct TraceStepsTests {
    static func fixture() throws -> [String: Any] {
        let url = Fixture.directory.deletingLastPathComponent()
            .appendingPathComponent("ui/steps.json")
        let json = try JSONSerialization.jsonObject(with: Data(contentsOf: url))
        return try #require(json as? [String: Any])
    }

    static let approval = PendingView.approval(
        .init(id: 1, title: "fetch example.com", kind: .network, previewKind: .text))

    /// A case's cell as the fixture gives it.
    static func cell(_ v: [String: Any]) -> StepCell {
        let kinds: [String: CellKind] = [
            "user": .user, "assistant": .assistant, "thinking": .thinking, "note": .note,
            "tool": .tool, "notice": .notice, "report": .report, "divider": .divider,
        ]
        let title = v["title"] as? String ?? ""
        let summary = (v["summary"] as? [String: Any]).map {
            ToolSummary(
                ok: $0["ok"] as? Bool ?? false, title: title, detail: $0["detail"] as? String,
                elapsedMs: ($0["elapsed_ms"] as? NSNumber)?.intValue ?? 0)
        }
        return StepCell(
            kind: kinds[v["kind"] as? String ?? ""] ?? .unknown, text: v["text"] as? String ?? "",
            title: title, label: v["label"] as? String, streaming: v["streaming"] as? Bool ?? false,
            elapsedMs: (v["elapsed_ms"] as? NSNumber)?.intValue, summary: summary,
            call: v["call"] as? String)
    }

    /// A case's sub-agents' nodes, by call.
    static func agents(_ c: [String: Any]) throws -> [String: AgentView] {
        let list = c["agents"] as? [Any] ?? []
        let data = try JSONSerialization.data(withJSONObject: list)
        let nodes = try JSONDecoder().decode([AgentView].self, from: data)
        return Dictionary(nodes.map { ($0.call, $0) }, uniquingKeysWith: { _, b in b })
    }

    /// A case's requests: its approval, then its sub-agents' (ids 10, 11, …).
    static func pending(_ c: [String: Any]) -> [PendingView] {
        var out: [PendingView] = (c["approval"] as? Bool ?? false) ? [approval] : []
        for (i, p) in (c["pending"] as? [[String: Any]] ?? []).enumerated() {
            out.append(
                .approval(
                    .init(
                        id: RequestID(10 + i), title: "bash cargo test", kind: .execute,
                        previewKind: .command, agent: p["agent"] as? String,
                        call: p["call"] as? String)))
        }
        return out
    }

    /// A row as the fixture writes it, compared as JSON.
    static func json(_ row: StepRow) -> NSDictionary {
        switch row {
        case .cell(let i):
            return ["cell": i]
        case .step(let s):
            var v: [String: Any] = [
                "cells": s.cells, "title": s.title, "actions": s.actions,
                "elapsed_ms": s.elapsedMs, "state": s.state.rawValue, "meta": s.meta(),
            ]
            switch s.narration {
            case .note(let i): v["narration"] = ["note": i]
            case .text(let i): v["narration"] = ["text": i]
            case nil: break
            }
            if s.task {
                v["task"] = true
                v["agents"] = s.agents
            }
            return ["step": v] as NSDictionary
        }
    }

    @Test("every case gives the rows low_view gives")
    func cases() throws {
        let cases = try #require(try Self.fixture()["cases"] as? [[String: Any]])
        #expect(cases.count >= 9)
        for c in cases {
            let name = c["name"] as? String ?? "?"
            let cells = try #require(c["cells"] as? [[String: Any]]).map(Self.cell)
            let rows = TranscriptSteps.steps(
                cells, pending: Self.pending(c), agents: try Self.agents(c),
                busy: c["busy"] as? Bool ?? false)
            let want = try #require(c["rows"] as? [NSDictionary])
            let have = rows.map(Self.json)
            #expect(have == want, "\(name)")
        }
    }

    @Test("titles are first sentences, cut at a word; a waiting step is spoken as waiting")
    func titles() {
        #expect(
            TranscriptSteps.stepTitle("Checking the lexer. Then tests.") == "Checking the lexer")
        #expect(TranscriptSteps.stepTitle("Is it `peek()`? Maybe.") == "Is it peek()?")
        #expect(TranscriptSteps.stepTitle("Reading src/lib.rs now") == "Reading src/lib.rs now")
        #expect(TranscriptSteps.stepTitle("Plan:\nfirst this") == "Plan")
        #expect(TranscriptSteps.stepTitle("e.g. this") == "e.g")
        let long = TranscriptSteps.stepTitle(String(repeating: "word ", count: 30))
        #expect(long.hasSuffix("…") && long.count <= 80)
        let live = TraceStep(
            narration: nil, cells: [1, 2, 3, 4], title: "x", actions: 4, elapsedMs: 0,
            state: .live)
        #expect(live.meta() == "live")
        var waiting = live
        waiting.state = .waiting
        #expect(waiting.meta() == "waiting")
        #expect(Array(live.liveRows) == [2, 3, 4])
    }
}
