import Foundation
import LowModels
import LowProtocol
import Testing

/// A sub-agent's `task` row and its relayed approvals, and MCP tools' rows and cards, with
/// the cases of `low-view`'s `group.rs` and `format.rs` tests (docs/agents.md).
@Suite("Sub-agent rows and cards, and MCP tool rows")
struct SubAgentTests {
    func task(streaming: Bool, summary: ToolSummary? = nil) -> ToolStep {
        ToolStep(title: "task Find the parser", streaming: streaming, summary: summary)
    }

    @Test("a running task row says its newest step and the time")
    func running() {
        let step = task(streaming: true)
        #expect(step.verb == "task")
        #expect(step.argument == "Find the parser")
        #expect(ToolDetails.text(step, state: .running, elapsedSecs: 3) == "0:03")
        let output = "grep parse src\nbash cargo test\n  failed: exit 101\n"
        #expect(ToolDetails.taskStep(output) == "bash cargo test")
        #expect(
            ToolDetails.text(step, state: .running, elapsedSecs: 12, output: output)
                == "bash cargo test · 0:12")
        // The report after the steps is set off by an empty line.
        let done = output + "read src/parse.rs\n\nIt is in src/parse.rs:12.\n\nsub-agent log: x\n"
        #expect(ToolDetails.taskStep(done) == "read src/parse.rs")
        #expect(ToolDetails.taskStep("") == nil)
    }

    @Test("a relayed approval puts the task row in waiting for approval")
    func waiting() {
        let ask = PendingView.approval(
            .init(
                id: RequestID(rawValue: 1), title: "bash cargo test", kind: .execute,
                previewKind: .command, agent: "Find the parser"))
        let step = task(streaming: true)
        #expect(step.state(ask) == .waiting)
        #expect(ToolDetails.text(step, state: .waiting, elapsedSecs: 0) == "waiting for approval")
    }

    @Test("a finished task row says its steps and tokens and its time, not its report's tokens")
    func done() {
        let summary = ToolSummary(
            ok: true, title: "task Find the parser", detail: "12 steps · 48K tokens",
            tokens: 900, elapsedMs: 32000)
        let step = task(streaming: false, summary: summary)
        #expect(step.state(nil) == .done)
        #expect(
            ToolDetails.text(step, state: .done, elapsedSecs: 0)
                == "12 steps · 48K tokens · 32.0 s")
        let stopped = ToolSummary(ok: false, title: "task x", detail: "interrupted")
        #expect(task(streaming: false, summary: stopped).state(nil) == .stopped)
        // Other rows keep their tokens.
        let read = ToolStep(
            title: "read a.rs", streaming: false,
            summary: ToolSummary(ok: true, title: "read a.rs", tokens: 1432))
        #expect(ToolDetails.text(read, state: .done, elapsedSecs: 0) == "1.4K tok")
    }

    @Test("neither a task nor an MCP tool's row folds between read-only steps")
    func neverFolds() {
        let ok = { (title: String) in
            Cell(
                index: 0, version: 1, kind: .tool, title: title, streaming: false,
                summary: ToolSummary(ok: true, title: title))
        }
        var cells = [
            ok("read a.rs"), ok("task Find the parser"), ok("read b.rs"),
            ok("mcp github:search_issues"), ok("grep x"),
        ]
        for i in cells.indices { cells[i].index = i }
        let rows = TranscriptGrouping.rows(cells: cells, firstPending: nil)
        #expect(rows.count == 5)
        let mcp = ToolStep(title: "mcp github:search_issues", streaming: false, summary: nil)
        #expect(mcp.verb == ToolStep.mcp)
        #expect(mcp.argument == "github:search_issues")
        #expect(!mcp.isReadOnly)
    }

    @Test("a relayed approval names its sub-agent; an MCP tool's card names its server")
    func cards() {
        let relayed = PendingView.Approval(
            id: RequestID(rawValue: 1), title: "bash cargo test", kind: .execute,
            previewKind: .command, agent: "Find the parser")
        #expect(relayed.fromLine == "From the sub-agent: Find the parser")
        #expect(relayed.prompt == ApprovalPrompt.of(title: "bash cargo test"))
        let own = PendingView.Approval(
            id: RequestID(rawValue: 2), title: "mcp github:search_issues", kind: .mcp,
            previewKind: .text, suggestedRule: "mcp(github:search_issues)")
        #expect(own.fromLine == nil)
        #expect(own.prompt.text == "MCP tool · github")
        #expect(own.prompt.mono == "github")
        #expect(PendingView.Approval.mcpServer("mcp a:b:c") == "a")
        #expect(PendingView.Approval.mcpServer("bash mcp") == nil)
    }
}
