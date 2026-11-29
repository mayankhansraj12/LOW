import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// Tool rows and groups (5.20), with the cases of `low-view`'s `group.rs` tests.
@Suite("Tool rows and the folding of read-only steps (5.20)")
struct ToolStepsTests {
    /// How a step ended: still running, finished well with its tokens, failed, denied.
    enum Step {
        case runs
        case ok(Int)
        case fails
        case denied
    }

    /// Cells as the host sends them; a title of "note" is a notice between the steps.
    func cells(_ steps: [(String, Step)]) -> [Cell] {
        steps.enumerated().map { i, step in
            let (title, outcome) = step
            if title == "note" {
                return Cell(index: i, version: 1, kind: .notice, level: .info, text: "a note")
            }
            let summary: ToolSummary? =
                switch outcome {
                case .runs: nil
                case .ok(let tokens): ToolSummary(ok: true, title: title, tokens: tokens)
                case .fails: ToolSummary(ok: false, title: title, detail: "exit 2")
                case .denied: ToolSummary(ok: false, title: title, detail: "denied")
                }
            let streaming: Bool =
                if case .runs = outcome { true } else { false }
            return Cell(
                index: i, version: 1, kind: .tool, title: title, streaming: streaming,
                summary: summary)
        }
    }

    /// The rows as letters: `c` a cell of its own, `g3` a group of three, `r` running.
    func shape(_ rows: [TranscriptRow]) -> String {
        rows.map { row in
            switch row {
            case .cell: "c"
            case .group(let g): "g\(g.cells.count)\(g.running ? "r" : "")"
            case .step: "s"
            }
        }.joined(separator: " ")
    }

    func rows(_ steps: [(String, Step)], pending: PendingView? = nil) -> [TranscriptRow] {
        TranscriptGrouping.rows(cells: cells(steps), firstPending: pending)
    }

    @Test("two or more finished read-only steps fold; a failed one ends the group")
    func folding() {
        let cases: [([(String, Step)], String)] = [
            // Two or more finished read-only steps fold.
            ([("read a.rs", .ok(10)), ("grep foo", .ok(5))], "g2"),
            ([("read a.rs", .ok(10))], "c"),
            // A failed one ends the group and has its own row.
            ([("read a.rs", .ok(1)), ("glob *.rs", .ok(1)), ("read b.rs", .fails)], "g2 c"),
            ([("read a.rs", .ok(1)), ("read b.rs", .fails), ("read c.rs", .ok(1))], "c c c"),
            // Other verbs and other cells break the run.
            ([("read a.rs", .ok(1)), ("edit a.rs", .ok(1)), ("read a.rs", .ok(1))], "c c c"),
            ([("read a.rs", .ok(1)), ("note", .ok(0)), ("read b.rs", .ok(1))], "c c c"),
            ([("bash ls", .ok(1)), ("bash ls", .ok(1))], "c c"),
            // A running last step joins the group, and its title is the argument; alone
            // it is a row.
            ([("read a.rs", .ok(1)), ("grep x", .ok(1)), ("read c.rs", .runs)], "g3r"),
            ([("read a.rs", .ok(1)), ("fetch x.org", .runs)], "g2r"),
            ([("read a.rs", .runs)], "c"),
            ([("fetch x.org", .denied), ("read a.rs", .ok(1))], "c c"),
        ]
        for (steps, want) in cases {
            #expect(shape(rows(steps)) == want, "\(steps.map(\.0))")
        }
    }

    @Test("a step that waits for approval is not folded")
    func waiting() {
        let steps: [(String, Step)] = [("read a.rs", .ok(1)), ("fetch x.org", .runs)]
        let approval = PendingView.approval(
            .init(id: 1, title: "fetch x.org", kind: .network, previewKind: .text))
        #expect(shape(rows(steps, pending: approval)) == "c c")
        let fetch = try! #require(ToolStep(cells(steps)[1]))
        #expect(fetch.state(approval) == .waiting)
        #expect(ToolDetails.text(fetch, state: .waiting, elapsedSecs: 0) == "waiting for approval")
        let ask = PendingView.ask(.init(id: 2, question: "?"))
        #expect(fetch.state(ask) == .running)
        #expect(shape(rows(steps, pending: ask)) == "g2r")
    }

    @Test("groups count files, searches and pages, and say what they cost to read")
    func counts() throws {
        let steps: [(String, Step)] = [
            ("read src/lib.rs:1-150", .ok(1400)), ("read src/lib.rs:150-212", .ok(600)),
            ("read tests/parser.rs", .ok(2000)), ("grep peek", .ok(300)),
            ("glob src/**/*.rs", .ok(200)), ("read src/lexer.rs", .ok(1800)),
            ("read Cargo.toml", .ok(0)),
        ]
        guard case .group(let g) = try #require(rows(steps).first) else {
            Issue.record("a group")
            return
        }
        #expect([g.files, g.searches, g.pages, g.tokens] == [Int]([4, 2, 0, 6300]))
        #expect(g.cells == 0..<7)
        #expect(g.argument(newestTitle: "read Cargo.toml") == "4 files, 2 searches")
        #expect(g.details(readTps: 123.5) == "6.3K tok · 51 s to read")
        #expect(g.details(readTps: nil) == "6.3K tok")
        guard case .group(let pages) = rows([("fetch a.org", .ok(5)), ("grep x", .ok(5))])[0]
        else {
            Issue.record("a group")
            return
        }
        #expect(pages.counts == "1 search, 1 page")

        let running = rows([("read a.rs", .ok(5)), ("grep x", .ok(5)), ("read b.rs", .runs)])
        guard case .group(let r) = running[0] else {
            Issue.record("a group")
            return
        }
        #expect(r.argument(newestTitle: "read b.rs") == "read b.rs")
        #expect(r.details(readTps: 100) == "step 3")
        #expect(r.counts == "1 file, 1 search")
        #expect(TranscriptRow.group(r).id == -1)
        #expect(TranscriptRow.cell(4).id == 4)
    }

    @Test("tool rows state their outcome")
    func states() {
        let cells = cells([
            ("read a.rs", .ok(1432)), ("bash cargo test", .fails), ("fetch x.org", .denied),
            ("bash sleep 9", .runs),
        ])
        let steps = cells.compactMap(ToolStep.init)
        let states = steps.map { $0.state(nil) }
        #expect(states == [.done, .failed, .denied, .running])
        #expect(ToolDetails.text(steps[0], state: .done, elapsedSecs: 0) == "1.4K tok")
        #expect(ToolDetails.text(steps[1], state: .failed, elapsedSecs: 0) == "exit 2")
        #expect(ToolDetails.text(steps[2], state: .denied, elapsedSecs: 0) == "denied")
        #expect(ToolDetails.text(steps[3], state: .running, elapsedSecs: 3.4) == "0:03")
        let stopped = ToolStep(title: "bash sleep 9", streaming: false, summary: nil)
        #expect(stopped.state(nil) == .stopped)
        #expect(ToolDetails.text(stopped, state: .stopped, elapsedSecs: 0) == "stopped")
        let interrupted = ToolSummary(ok: false, title: "bash", detail: "interrupted")
        #expect(
            ToolCallState(streaming: false, summary: interrupted, firstPending: nil) == .stopped)
        let read = ToolStep.verbAndArgument("read  tests/parser.rs:1-150")
        #expect(read.verb == "read" && read.argument == "tests/parser.rs:1-150")
        let todo = ToolStep.verbAndArgument("todo")
        #expect(todo.verb == "todo" && todo.argument.isEmpty)
    }

    @Test("each step on its own row, or every card open, never folds")
    func modes() {
        let steps: [(String, Step)] = [("read a.rs", .ok(1)), ("grep x", .ok(1))]
        for mode in [ToolStepsMode.separate, .open] {
            let rows = TranscriptGrouping.rows(cells: cells(steps), firstPending: nil, mode: mode)
            #expect(shape(rows) == "c c")
        }
    }

    @Test("edit and write show their line counts, read from the diff's hunks")
    func diffCounts() throws {
        let diff = """
            diff --git a/src/lexer.rs b/src/lexer.rs
            --- a/src/lexer.rs
            +++ b/src/lexer.rs
            @@ -40,4 +40,4 @@ impl Lexer {
                 pub fn peek(&mut self) -> Option<&Token> {
            -        let tok = self.next()?;
            +        let tok = self.scan()?;
            +        self.peeked = Some(tok);
                     Some(tok)
            --- removed line that starts like a header
            @@ -118 +119 @@ fn tokens_after_comment() {
            -a
            +b
            \\ No newline at end of file
            diff --git a/new.rs b/new.rs
            --- /dev/null
            +++ b/new.rs
            @@ -0,0 +1,2 @@
            +fn main() {}
            +
            """
        #expect(ToolDetails.diffCounts(diff) == DiffCounts(added: 5, removed: 3))
        let kinds = DiffText.lines(diff).map(\.kind)
        #expect(kinds.filter { $0 == .hunk }.count == 3)
        #expect(kinds[9] == .removed)
        #expect(kinds[13] == .note)
        #expect(ToolDetails.diffCounts("Created benches/many0.rs (23 lines).") == nil)
        #expect(DiffCounts(added: 18, removed: 4).text == "+18 \u{2212}4")
        #expect(DiffCounts(added: 0, removed: 4).text == "\u{2212}4")
        #expect(DiffCounts(added: 0, removed: 0).text == "+0")

        // The edit of the tools fixture: its row shows the counts, not the summary.
        var appended: [String] = []
        for case .session(let update) in try Fixture.named("chat_tools_approval").events() {
            for case .append(4, _, let text) in update.cells { appended.append(text) }
        }
        let output = try #require(appended.first)
        let edit = ToolStep(
            title: "edit src/parse.rs", streaming: false,
            summary: ToolSummary(ok: true, title: "edit src/parse.rs", detail: "4 lines changed"))
        #expect(
            ToolDetails.text(edit, state: .done, elapsedSecs: 0, output: output) == "+1 \u{2212}3")
        #expect(
            ToolDetails.text(edit, state: .done, elapsedSecs: 0, output: output, outputIsCut: true)
                == "4 lines changed")
    }
}
