import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

@MainActor
@Suite("Diff rows: line numbers from the hunk headers")
struct DiffNumberingTests {
    /// Every `DiffLine` list the fixtures carry: approval previews and `session.diff`.
    private func fixtureDiffs() throws -> [[DiffLine]] {
        var diffs: [[DiffLine]] = []
        for name in try Fixture.names() {
            for line in try Fixture.named(name).lines {
                if let params = line.message["params"], let pending = params["pending"] {
                    for case .approval(let a) in try pending.decode([PendingView].self)
                    where a.previewKind == .diff {
                        diffs.append(a.preview)
                    }
                }
                if let result = line.message["result"], let lines = result["lines"],
                    result["path"] != nil
                {
                    diffs.append(try lines.decode([DiffLine].self))
                }
            }
        }
        return diffs
    }

    @Test("numbers computed from the hunk headers equal the host's on every fixture")
    func fixtures() throws {
        let diffs = try fixtureDiffs()
        #expect(diffs.count >= 2)
        for lines in diffs {
            let numbered = DiffNumbering.rows(lines)
            // Without the host's numbers, the headers give the same.
            let bare = lines.map { DiffLine($0.k, $0.t, c: $0.c) }
            #expect(DiffNumbering.rows(bare) == numbered)
            // And they are the host's.
            let body = lines.filter { [.ctx, .add, .del].contains($0.k) }
            let rows = numbered.filter { [.context, .added, .removed].contains($0.kind) }
            #expect(rows.map(\.old) == body.map(\.o))
            #expect(rows.map(\.new) == body.map(\.n))
            // File headers are not shown.
            #expect(!numbered.contains { $0.text.hasPrefix("--- ") || $0.text.hasPrefix("+++ ") })
        }
    }

    @Test("the edit approval of the tools fixture")
    func approvalPreview() throws {
        var found: PendingView.Approval?
        for line in try Fixture.named("chat_tools_approval").lines where found == nil {
            guard let pending = line.message["params"]?["pending"] else { continue }
            for case .approval(let a) in try pending.decode([PendingView].self)
            where a.previewKind == .diff {
                found = a
            }
        }
        let edit = try #require(found)
        #expect(edit.title == "edit src/parse.rs")
        let rows = DiffNumbering.rows(edit.preview)
        #expect(
            rows.map(\.kind) == [
                .hunk, .context, .context, .removed, .removed, .removed, .added, .context, .context,
            ])
        #expect(rows.map(\.old) == [nil, 41, 42, 43, 44, 45, nil, 46, 47])
        #expect(rows.map(\.new) == [nil, 41, 42, nil, nil, nil, 43, 44, 45])
        // The one-column form: the new number, or the old one on removed lines.
        #expect(rows.map(\.number) == [nil, 41, 42, 43, 44, 45, 43, 44, 45])
        #expect(DiffNumbering.counts(edit.preview) == (added: 1, removed: 3))
    }

    static let unified = """
        diff --git a/src/lexer.rs b/src/lexer.rs
        index 1c2d3e4..5f6a7b8 100644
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
        new file mode 100644
        --- /dev/null
        +++ b/new.rs
        @@ -0,0 +1,2 @@
        +fn main() {}
        +

        """

    /// The same diff and expectations as `low_view::format`'s test.
    @Test("a unified diff as text is numbered as low-view numbers it")
    func unified() {
        let rows = DiffNumbering.rows(DiffNumbering.parse(unified: Self.unified))
        let got = rows.map {
            [String(describing: $0.kind), "\($0.old ?? -1)", "\($0.new ?? -1)", $0.text]
        }
        let want: [[String]] = [
            ["hunk", "-1", "-1", "@@ -40,4 +40,4 @@ impl Lexer {"],
            ["context", "40", "40", "    pub fn peek(&mut self) -> Option<&Token> {"],
            ["removed", "41", "-1", "        let tok = self.next()?;"],
            ["added", "-1", "41", "        let tok = self.scan()?;"],
            ["added", "-1", "42", "        self.peeked = Some(tok);"],
            ["context", "42", "43", "        Some(tok)"],
            ["removed", "43", "-1", "-- removed line that starts like a header"],
            ["hunk", "-1", "-1", "@@ -118 +119 @@ fn tokens_after_comment() {"],
            ["removed", "118", "-1", "a"],
            ["added", "-1", "119", "b"],
            ["note", "-1", "-1", "No newline at end of file"],
            ["hunk", "-1", "-1", "@@ -0,0 +1,2 @@"],
            ["added", "-1", "1", "fn main() {}"],
            ["added", "-1", "2", ""],
        ]
        #expect(got == want)
        #expect(
            rows.map(\.number) == [nil, 40, 41, 41, 42, 43, 43, nil, 118, 119, nil, nil, 1, 2])
        #expect(DiffNumbering.hunkHeader("@@ -118 +119 @@ fn x")! == (118, 1, 119, 1))
        #expect(DiffNumbering.hunkHeader("@@ -1,2 +3 @@")! == (1, 2, 3, 1))
        #expect(DiffNumbering.hunkHeader("not a header") == nil)
    }

    @Test("binary files and diffs over 1 MB are not drawn")
    func bodies() {
        let binary = [
            DiffLine(.meta, "--- a/img.png"), DiffLine(.meta, "+++ b/img.png"),
            DiffLine(.meta, "Binary files a/img.png and b/img.png differ"),
        ]
        #expect(DiffNumbering.body(binary) == .binary)
        #expect(
            DiffNumbering.body(
                DiffNumbering.parse(unified: "Binary files a/x.png and b/x.png differ\n"))
                == .binary)
        let big =
            [DiffLine(.hunk, "@@ -1 +1 @@")]
            + (0..<2000).map {
                DiffLine(.add, String(repeating: "x", count: 600), n: $0 + 1)
            }
        guard case .tooLarge(let bytes) = DiffNumbering.body(big) else {
            Issue.record("expected too large")
            return
        }
        #expect(bytes > DiffNumbering.maxBytes)
        #expect(StatusFormat.bytes(bytes) == "1 MB")
        guard case .rows(let rows) = DiffNumbering.body(Array(big.prefix(10))) else {
            Issue.record("expected rows")
            return
        }
        #expect(rows.count == 10)
    }

    /// The inspector keeps a diff view of its own (`InspectorDiffView`, for the hunk that
    /// "Comment to the agent" names); its rows come from the shared numbering.
    @Test("the inspector's diff rows number every fixture diff as the shared rows do")
    func inspectorRowsAgree() throws {
        struct Line: Equatable {
            var kind: DiffRowKind
            var old: Int?
            var new: Int?
            var text: String
        }
        let diffs = try fixtureDiffs()
        #expect(!diffs.isEmpty)
        for lines in diffs {
            let shared = DiffNumbering.rows(lines).map {
                Line(kind: $0.kind, old: $0.old, new: $0.new, text: $0.text)
            }
            let inspector = DiffRows(lines, showAll: true).rows.map {
                Line(kind: $0.kind, old: $0.old, new: $0.new, text: $0.text)
            }
            #expect(inspector == shared)
        }
    }

    @Test("the host's syntax classes ride on the rows; hunk headers and notes have none")
    func classesRide() {
        let runs = [DiffRun(3, .keyword), DiffRun(1), DiffRun(3, .func)]
        let rows = DiffNumbering.rows([
            DiffLine(.hunk, "@@ -1,1 +1,1 @@"), DiffLine(.del, "let x", o: 1, c: runs),
            DiffLine(.add, "let y", n: 1), DiffLine(.meta, "\\ No newline at end of file"),
        ])
        #expect(rows.map(\.classes) == [nil, runs, nil, nil])
        // The hunk keeps them, and word marks are worked out with it, by row id.
        let file = ReviewFile(
            Diff(
                path: "a.rs",
                lines: [
                    DiffLine(.hunk, "@@ -1,1 +1,1 @@"), DiffLine(.del, "let x = 1;", o: 1, c: runs),
                    DiffLine(.add, "let x = 2;", n: 1),
                ]))
        let hunk = file.hunks[0]
        #expect(hunk.rows[0].classes == runs)
        #expect(hunk.marks == DiffWords.paired(hunk.rows))
        #expect(hunk.marks[hunk.rows[0].id] != nil && hunk.marks[hunk.rows[1].id] != nil)
    }
}
