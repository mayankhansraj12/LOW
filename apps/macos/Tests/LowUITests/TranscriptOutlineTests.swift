import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

@testable import LowUI

/// Replaying the chat fixtures yields the expected outline (12.4, M3): the role, name,
/// value and state of each block as assistive technology finds it (8.3). Long lines are
/// cut at 96 characters.
@MainActor
@Suite("The transcript's outline for the chat fixtures")
struct TranscriptOutlineTests {
    let epoch = Date(timeIntervalSince1970: 0)

    func outline(_ model: TranscriptModel) -> [String] {
        TranscriptA11y.outline(model, now: epoch).map { cut($0) }
    }

    @Test("chat_basic: two turns, reasoning folded as a row")
    func basic() throws {
        let replay = try TranscriptReplay("chat_basic", id: TranscriptReplay.basic)
        #expect(
            outline(replay.transcript) == [
                "list | Conversation",
                "  item | You | What does this project do?",
                "  item | LOW | parsekit is a small parser combinator library for Rust. It builds parsers out of…",
                "  item | You | Show me how to parse a number.",
                "  button | Reasoning | 16 words | collapsed",
                "  item | LOW | Use digit1 and map the text to a number:\\nuse parsekit::{digit1, map};\\n\\nfn num…",
            ])
        #expect(
            ReasoningRow.label(streaming: false, words: 16, elapsedMs: 880) == "Thought 1 s")
        #expect(
            ReasoningRow.label(streaming: true, words: 16, elapsedMs: nil) == "Thinking · 16 words")
        #expect(
            ReasoningRow.label(streaming: false, words: 1, elapsedMs: nil) == "Thought · 1 word")
        #expect(ReasoningRow.seconds(14_200) == "14 s")
        #expect(ReasoningRow.seconds(65_000) == "1:05")
    }

    /// The session `screens/<name>.jsonl` attaches, as its attach reply has it.
    func screen(_ name: String) throws -> TranscriptModel {
        let url = Fixture.directory.deletingLastPathComponent()
            .appendingPathComponent("ui/screens/\(name).jsonl")
        let fixture = try Fixture(contentsOf: url)
        let attach = try #require(fixture.lines.first { $0.method == "session.attach" })
        let reply = try #require(fixture.lines.first { $0.isReply && $0.id == attach.id })
        let state = try #require(reply.message["result"]).decode(SessionState.self)
        let session = SessionModel(id: state.id, client: FakeHost(), env: .testing())
        session.reset(state)
        return session.transcript
    }

    @Test("live-search: the running search is a live row, the done one its step's row")
    func liveSearch() throws {
        let model = try screen("live-search")
        let lines = outline(model)
        #expect(lines.contains("  button | Web search: rust 2027 gen blocks | running"), "\(lines)")
        let live = try #require(model.cells.first { $0.search?.id == "srvtoolu_02" })
        let row = try #require(ToolRowInfo(model, live, now: epoch))
        #expect(row.state == .running)
        #expect(row.verb == "Searching the web" && row.argument == "rust 2027 gen blocks\u{2026}")
        #expect(row.details.isEmpty && !row.hasOutput)
        let done = try #require(model.cells.first { $0.search?.id == "srvtoolu_01" })
        let doneRow = try #require(ToolRowInfo(model, done, now: epoch))
        #expect(doneRow.state == .done)
        #expect(doneRow.verb == "Searched the web" && doneRow.details == "5 results")
        // The same replay finished (`search.jsonl`): the rows the live ones turned into.
        let finished = try screen("search")
        let failed = try #require(finished.cells.first { $0.search?.id == "srvtoolu_02" })
        let failedRow = try #require(ToolRowInfo(finished, failed, now: epoch))
        #expect(failedRow.verb == "Web search failed" && failedRow.state == .failed)
        #expect(failed.index == live.index, "the same cell")
    }

    @Test("chat_tools_approval: the edit waits below a scrolled view; then every tool's outcome")
    func tools() throws {
        let replay = try TranscriptReplay(
            "chat_tools_approval", id: TranscriptReplay.tools, through: 2)
        replay.transcript.userScrolled(.up, distanceFromEnd: 200)
        replay.play(through: 3)
        #expect(
            outline(replay.transcript) == [
                "list | Conversation",
                "  item | You | The test number_accepts_leading_zeros fails in @src/parse.rs. Fix it.",
                "  text | attached @src/parse.rs (58 of 58 lines)",
                "  button | Updated the plan | 1 action | collapsed",
                "  item | LOW | number rejects a leading zero on purpose, but the test expects 007 to parse as 7…",
                "  button | Edited src/parse.rs | waiting | expanded",
                "  button | edit src/parse.rs | waiting for approval",
                "  button | Approval needed",
            ])
        replay.play(through: 11)
        replay.transcript.jumpToLatest()
        #expect(
            outline(replay.transcript).suffix(2) == [
                "  button | ask Run the whole test suite, or only the parser tests? | done, answered | collapsed",
                "  button | bash cargo test | running, 0:00 | expanded",
            ])
        replay.play()
        #expect(
            outline(replay.transcript) == [
                "list | Conversation",
                "  item | You | The test number_accepts_leading_zeros fails in @src/parse.rs. Fix it.",
                "  text | attached @src/parse.rs (58 of 58 lines)",
                "  button | Updated the plan | 1 action | collapsed",
                "  item | LOW | number rejects a leading zero on purpose, but the test expects 007 to parse as 7…",
                "  button | Edited src/parse.rs, used 2 tools, ran 2 commands | 5 actions · 0:01 | collapsed",
                "  item | LOW | What changed\\n1. number no longer rejects a leading zero, so 007 parses as 7.\\n2…",
            ])
    }

    @Test("paging: show earlier, the cut tool output, and a rewind")
    func paging() async throws {
        let replay = try TranscriptReplay(
            "paging", id: TranscriptReplay.paged, window: 3, through: 0)
        let t = replay.transcript
        #expect(
            outline(t) == [
                "list | Conversation",
                "  button | Show 7 earlier messages | 10 in all",
                "  button | Edited benches/many0.rs, ran cargo bench --bench many0 | 2 actions · 0:01 | collapsed",
                "  item | LOW | Added benches/many0.rs. On this machine:\\ninput | time per run\\n1 KB | 2.07 µs\\n…",
            ])
        // The fixture records pages of 3: three pages reach the start.
        for _ in 0..<3 { try await t.loadEarlier() }
        #expect(!t.hasEarlier)
        #expect(
            outline(t) == [
                "list | Conversation",
                "  item | You | Add a benchmark for many0",
                "  button | Explored 1 file | 1 action | collapsed",
                "  item | LOW | Which inputs should it cover?",
                "  item | You | 1 KB and 1 MB of repeated `ab`.",
                "  item | LOW | I'll add a [[bench]] entry and a benchmark file.",
                "  button | Edited 2 files, ran cargo bench --bench many0 | 3 actions · 0:02 | collapsed",
                "  item | LOW | Added benches/many0.rs. On this machine:\\ninput | time per run\\n1 KB | 2.07 µs\\n…",
            ])
        replay.play()
        #expect(
            outline(t) == [
                "list | Conversation",
                "  item | You | Add a benchmark for many0",
                "  button | Explored 1 file | 1 action | collapsed",
                "  item | LOW | Which inputs should it cover?",
                "  text | rewound",
            ])
        #expect(EarlierButton.title(1) == "Show 1 earlier message")
        #expect(EarlierButton.total(1240) == "1,240 in all")
    }

    @Test("composer: notices, a model switch, reports open until the next message, dividers")
    func composer() throws {
        let replay = try TranscriptReplay(
            "composer", id: TranscriptReplay.basic, through: 7)
        #expect(
            outline(replay.transcript).suffix(3) == [
                "  text | Switched to claude-sonnet-5; the conversation is sent again in full (2K tokens).",
                "  button | Context | expanded",
                "  button | Stats | expanded",
            ])
        replay.play(through: 16)
        #expect(
            outline(replay.transcript).dropFirst(3) == [
                "  text | Switched to claude-sonnet-5; the conversation is sent again in full (2K tokens).",
                "  button | Context | collapsed",
                "  button | Stats | collapsed",
                "  text | pin 1 saved; it goes with your next message and survives compaction",
                "  text | removed pin 1",
                "  text | added to LOW.md",
                "  text | added to LOW.md",
                "  text | memory reloaded",
                "  text | memory reloaded (the context restarts; ~5s to re-read)",
                "  text | Compacting 1940 tokens (summary first, then ~6s to re-read the result).",
                "  text | context compacted · epoch 2",
                "  text | Compacted 1940 → 1906 tokens.",
                "  text | context cleared",
                "  item | You | Summarise the README.",
            ])
    }

    @Test("a live step shows its last three trace rows; folded, its line; opened, all of them")
    func steps() {
        let session = SessionModel(id: "s", client: FakeHost(), env: .testing())
        func read(_ i: Int, _ title: String, _ tokens: Int) -> Cell {
            Cell(
                index: i, version: 1, kind: .tool, title: title, text: "…",
                summary: ToolSummary(ok: true, title: title, tokens: tokens))
        }
        session.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: 5,
                cells: [
                    Cell(index: 0, version: 1, kind: .user, text: "Why does it fail?"),
                    read(1, "read src/lexer.rs:1-150", 1400), read(2, "grep peek", 300),
                    read(3, "read tests/parser.rs", 2000),
                    Cell(
                        index: 4, version: 1, kind: .tool, title: "read src/lib.rs", streaming: true
                    ),
                ],
                status: Status(busy: true, model: "local/m")))
        let t = session.transcript
        #expect(
            outline(t) == [
                "list | Conversation",
                "  item | You | Why does it fail?",
                "  button | Explored 3 files, 1 search | live | expanded",
                "  button | grep peek | done, 300 tok | collapsed",
                "  button | read tests/parser.rs | done, 2K tok | collapsed",
                "  button | read src/lib.rs | running, 0:00",
            ])
        guard case .step(let step) = t.rows.last else {
            Issue.record("a step")
            return
        }
        t.toggle(step: step)
        #expect(
            outline(t) == [
                "list | Conversation",
                "  item | You | Why does it fail?",
                "  button | Explored 3 files, 1 search | live | collapsed",
            ])
        t.toggle(step: step)
        #expect(
            outline(t).dropFirst(2) == [
                "  button | Explored 3 files, 1 search | live | expanded",
                "  button | read src/lexer.rs:1-150 | done, 1.4K tok | collapsed",
                "  button | grep peek | done, 300 tok | collapsed",
                "  button | read tests/parser.rs | done, 2K tok | collapsed",
                "  button | read src/lib.rs | running, 0:00",
            ])
        // Each on its own row: no steps.
        t.toolSteps = .separate
        #expect(outline(t).count == 6)
    }
}
