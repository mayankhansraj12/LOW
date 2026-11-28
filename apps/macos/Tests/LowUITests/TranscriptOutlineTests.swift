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
            ReasoningRow.label(streaming: false, words: 16, elapsedMs: 880) == "Thought for 1 s")
        #expect(
            ReasoningRow.label(streaming: true, words: 16, elapsedMs: nil) == "Thinking · 16 words")
        #expect(
            ReasoningRow.label(streaming: false, words: 1, elapsedMs: nil) == "Thought · 1 word")
        #expect(ReasoningRow.seconds(14_200) == "14 s")
        #expect(ReasoningRow.seconds(65_000) == "1:05")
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
                "  button | todo (2 items) | done, 0/2 done · 29 tok | collapsed",
                "  item | LOW | number rejects a leading zero on purpose, but the test expects 007 to parse as 7…",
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
                "  button | todo (2 items) | done, 0/2 done · 29 tok | collapsed",
                "  item | LOW | number rejects a leading zero on purpose, but the test expects 007 to parse as 7…",
                "  button | edit src/parse.rs | done, +1 \u{2212}3 | collapsed",
                "  button | ask Run the whole test suite, or only the parser tests? | done, answered | collapsed",
                "  button | bash cargo test | done, exit 0 · 8 lines · 159 tok · 1.0 s | collapsed",
                "  button | todo (2 items) | done, 2/2 done · 38 tok | collapsed",
                "  button | bash git commit -am \"Allow leading zeros in number\" && git push --force | denied | c…",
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
                "  button | write benches/many0.rs | done, 23 lines · 15 tok | collapsed",
                "  button | bash cargo bench --bench many0 | done, exit 0 · 106 lines · 1.7K tok · 1.7 s | colla…",
                "  item | LOW | Added benches/many0.rs. On this machine:\\ninput | time per run\\n1 KB | 2.07 µs\\n…",
            ])
        // The fixture records pages of 3: three pages reach the start.
        for _ in 0..<3 { try await t.loadEarlier() }
        #expect(!t.hasEarlier)
        #expect(
            outline(t) == [
                "list | Conversation",
                "  item | You | Add a benchmark for many0",
                "  button | read Cargo.toml | done, 7 of 7 lines · 42 tok | collapsed",
                "  item | LOW | Which inputs should it cover?",
                "  item | You | 1 KB and 1 MB of repeated `ab`.",
                "  button | Reasoning | 14 words | collapsed",
                "  item | LOW | I'll add a [[bench]] entry and a benchmark file.",
                "  button | edit Cargo.toml | done, +4 | collapsed",
                "  button | write benches/many0.rs | done, 23 lines · 15 tok | collapsed",
                "  button | bash cargo bench --bench many0 | done, exit 0 · 106 lines · 1.7K tok · 1.7 s | colla…",
                "  item | LOW | Added benches/many0.rs. On this machine:\\ninput | time per run\\n1 KB | 2.07 µs\\n…",
            ])
        replay.play()
        #expect(
            outline(t) == [
                "list | Conversation",
                "  item | You | Add a benchmark for many0",
                "  button | read Cargo.toml | done, 7 of 7 lines · 42 tok | collapsed",
                "  item | LOW | Which inputs should it cover?",
                "  text | rewound",
            ])
        #expect(EarlierButton.title(1) == "Show 1 earlier message")
        #expect(EarlierButton.total(1240) == "1,240 in all")
    }

    @Test("composer: notices, a warning, reports open until the next message, dividers")
    func composer() throws {
        let replay = try TranscriptReplay(
            "composer", id: TranscriptReplay.basic, through: 7)
        #expect(
            outline(replay.transcript).suffix(3) == [
                "  alert | switching to anthropic/claude-sonnet-5 inside a session is not supported yet; start a…",
                "  button | Context | expanded",
                "  button | Stats | expanded",
            ])
        replay.play(through: 16)
        #expect(
            outline(replay.transcript).dropFirst(3) == [
                "  alert | switching to anthropic/claude-sonnet-5 inside a session is not supported yet; start a…",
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

    @Test("read-only steps fold into one row; opened, the steps are listed under it")
    func groups() {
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
                "  button | Explored | 2 files, 1 search | collapsed",
            ])
        t.toggle(group: 1)
        #expect(
            outline(t) == [
                "list | Conversation",
                "  item | You | Why does it fail?",
                "  button | Explored | 2 files, 1 search | expanded",
                "    button | read src/lexer.rs:1-150 | done, 1.4K tok | collapsed",
                "    button | grep peek | done, 300 tok | collapsed",
                "    button | read tests/parser.rs | done, 2K tok | collapsed",
                "    button | read src/lib.rs | running, 0:00",
            ])
    }
}
