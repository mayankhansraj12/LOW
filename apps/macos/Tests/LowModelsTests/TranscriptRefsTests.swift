import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// Handles, references and forks in the transcript (plan-finish F5-06, F5-08, F5-11).
extension TranscriptTests {
    /// A turn: the user's message `#1`, two calls `#1.1` and `#1.2`, the answer `#1`.
    private func turn() -> [Cell] {
        [
            Cell(
                index: 0, version: 1, kind: .user, text: "Fix the flaky test\nplease", item: 1,
                handle: "#1"),
            Cell(
                index: 1, version: 1, kind: .tool, title: "read src/lexer.rs", text: "fn peek",
                item: 2, summary: ToolSummary(ok: true, title: "read src/lexer.rs"), handle: "#1.1"),
            Cell(
                index: 2, version: 1, kind: .tool, title: "bash cargo test", text: "ok", item: 2,
                summary: ToolSummary(ok: true, title: "bash cargo test"), label: "Run the tests",
                handle: "#1.2"),
            Cell(
                index: 3, version: 1, kind: .assistant,
                blocks: [Block(.paragraph, [Span("The fix works.")])], item: 3, handle: "#1"),
        ]
    }

    @Test("a cell keeps its handle and images, so a kept session's cells stay the same models")
    func handlesKept() {
        let model = attached(turn())
        let tool = model.transcript.cells[1]
        #expect(tool.handle == "#1.1")
        #expect(tool.cell == turn()[1])
        let before = model.transcript.cells.map(ObjectIdentifier.init)
        let version = tool.displayVersion
        model.reset(state(cells: turn()))
        #expect(model.transcript.cells.map(ObjectIdentifier.init) == before)
        // Unchanged, so not drawn again.
        #expect(tool.displayVersion == version)
    }

    @Test("Copy reference, Copy link, Quote in reply and Fork from here")
    func blockMenu() async throws {
        let env = AppEnvironment.testing()
        let model = SessionModel(id: id, client: FakeHost(), env: env)
        model.reset(state(cells: turn()))
        var forked: [ItemID?] = []
        model.onFork = { forked.append($0) }
        let transcript = model.transcript
        transcript.copyReference("#1.2")
        let clipboard = try #require(env.clipboard as? MemoryClipboard)
        #expect(clipboard.contents == "#1.2")
        transcript.copyLink("#1.2")
        #expect(clipboard.contents == "low://session/s1#1.2")
        #expect(
            LowLink.request(clipboard.contents ?? "")
                == .open(project: nil, session: id, at: "#1.2"))
        transcript.quote(transcript.cells[2])
        #expect(model.composer.draft == "> #1.2 Run the tests\n\n")
        transcript.fork(at: transcript.cells[1])
        #expect(forked == [2])
        // The rows' handles: a step is named by its first call.
        let handles = transcript.rows.map { transcript.handle(of: $0) }
        #expect(handles.first == "#1")
        #expect(handles.contains("#1.1"))
        #expect(TranscriptRef.quote(handle: nil, line: "hi") == "hi")
    }

    @Test("a reference chip's low: link goes to its block or file; a handle opens its block")
    func references() async throws {
        #expect(TranscriptRef.of("low:#1.2") == .handle("#1.2"))
        #expect(TranscriptRef.of("low:#6.3:120-140") == .handle("#6.3:120-140"))
        #expect(TranscriptRef.of("low:file:src/x.rs:40") == .file(path: "src/x.rs", line: 40))
        #expect(TranscriptRef.of("low:file:src/x.rs") == .file(path: "src/x.rs", line: nil))
        #expect(TranscriptRef.of("low://session/s1") == nil)
        #expect(TranscriptRef.of("https://example.org") == nil)
        #expect(TranscriptRef.file(path: "src/x.rs", line: 40).target == "src/x.rs:40")
        // The line or range is split off first, then the path decoded: a `:` in a path is
        // always `%3A`.
        #expect(
            TranscriptRef.of("low:file:src/x.rs:40-52")
                == .file(path: "src/x.rs", line: 40, end: 52))
        #expect(TranscriptRef.of("low:file:notes%3A12") == .file(path: "notes:12", line: nil))
        #expect(TranscriptRef.of("low:file:notes%3A12:7") == .file(path: "notes:12", line: 7))
        #expect(
            TranscriptRef.of("low:file:a%3A1%3A2:3-4") == .file(path: "a:1:2", line: 3, end: 4))
        #expect(
            TranscriptRef.of("low:file:my%20docs/caf%C3%A9%20menu.md:9")
                == .file(path: "my docs/café menu.md", line: 9))
        #expect(
            TranscriptRef.of("low:file:%E6%97%A5%E6%9C%AC/a.txt")
                == .file(path: "日本/a.txt", line: nil))
        // What is no line stays in the path.
        #expect(TranscriptRef.of("low:file:x.rs:4a") == .file(path: "x.rs:4a", line: nil))
        #expect(TranscriptRef.of("low:file:x.rs:4-") == .file(path: "x.rs:4-", line: nil))
        #expect(TranscriptRef.of("low:file::12") == .file(path: ":12", line: nil))
        #expect(TranscriptRef.of("low:file:") == nil)
        #expect(TranscriptRef.file(path: "a.rs", line: 3, end: 9).target == "a.rs:3-9")

        let env = AppEnvironment.testing()
        let model = SessionModel(id: id, client: FakeHost(), env: env)
        model.reset(state(cells: turn()))
        let transcript = model.transcript
        transcript.open(URL(string: "low:#1.2")!)
        await model.settle()
        #expect(transcript.cellRequest?.index == 2)
        #expect(transcript.cells[2].isOpen == true)
        #expect(model.revealing == nil)
        // A file reference opens the file, not the app's own scheme.
        transcript.fileExists = { _ in true }
        transcript.open(URL(string: "low:file:src/x.rs:40")!)
        let opened = try #require(env.urls as? RecordingURLOpener)
        #expect(opened.opened.last?.path == "/p/src/x.rs")
        // Other links leave the window.
        transcript.open(URL(string: "https://example.org")!)
        #expect(opened.opened.last?.absoluteString == "https://example.org")
    }

    @Test("a handle asked for before the session is attached is gone to once it is")
    func revealLater() async throws {
        let host = FakeHost()
        host.reply(
            RPC.CompleteRefs.self,
            with: RefList(refs: [RefItem(handle: "#1.1", kind: .call, title: "read", cell: 1)]))
        let model = SessionModel(id: id, client: host, env: .testing())
        model.reveal(handle: "1.1")
        #expect(model.revealing == "#1.1")
        model.reset(state(cells: turn()))
        await model.settle()
        #expect(model.transcript.cellRequest?.index == 1)
        #expect(model.revealing == nil)
        // A block before the cells held is found through complete.refs.
        let later = SessionModel(id: id, client: host, env: .testing())
        later.reset(state(cells: Array(turn().dropFirst(2)), total: 4))
        await later.transcript.reveal(handle: "#1.1")
        #expect(host.params(of: "complete.refs").count == 1)
    }
}
