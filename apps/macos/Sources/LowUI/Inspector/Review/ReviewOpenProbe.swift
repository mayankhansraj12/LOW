import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI

/// The self-test's `review_open_ms` (plan-finish L-05; `low_view::selftest::CaseReport`):
/// the Review tab opened on a change set of `files` files, two hunks each, at the
/// inspector's 360, in a window of its own that is never shown, from showing the tab to
/// its first frame drawn with the diffs of the files in view. The diffs come from a
/// `FakeHost` with the syntax classes the host sends (`DiffLine.c`), so the figure is the
/// tab's own cost, the same on the demo host and the real one.
@MainActor public enum ReviewOpenProbe {
    /// The change set of the self-test's `review` case.
    public static let files = 30

    /// Milliseconds from showing Review on `files` changed files to its first frame.
    public static func measure(files n: Int = files, look: Look = Look()) async -> Double {
        await measureBoth(files: n, look: look).first
    }

    /// From showing Review to its first frame (file headers at once, a skeleton where a
    /// diff is on its way, ui-spec 6.1.5), and to the frame with the diffs in view drawn.
    public static func measureBoth(files n: Int = files, look: Look = Look()) async -> (
        first: Double, loaded: Double
    ) {
        let host = FakeHost()
        let id: SessionID = "review-open-probe"
        let changes = (0..<n).map { i in
            ChangedFile(path: "src/mod\(i)/file\(i).rs", added: 9, removed: 3, hunks: 2)
        }
        host.reply(
            RPC.SessionAttach.self,
            with: SessionState(
                id: id, cwd: "/", totalCells: 0, cells: [], status: Status(model: "local/m"),
                changes: changes))
        let lines = ReviewOpenProbe.lines()
        host.on(RPC.SessionDiff.self) { q in Diff(path: q.path, lines: lines, rev: "probe") }
        let session = SessionModel(id: id, client: host, env: .testing())
        try? await session.attach()
        let inspector = session.inspector

        let clock = ContinuousClock()
        let start = clock.now
        inspector.show(.changes)
        inspector.appeared()
        let width: CGFloat = 360
        let height: CGFloat = 860
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: width, height: height),
            styleMask: [.borderless], backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        let view = NSHostingView(
            rootView: InspectorView(model: inspector)
                .frame(width: width, height: height)
                .look(look)
                .background(look.color(.background)))
        window.contentView = view
        func draw() {
            view.layoutSubtreeIfNeeded()
            if let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) {
                view.cacheDisplay(in: view.bounds, to: rep)
            }
        }
        draw()
        let first = clock.now - start
        // The sections in view asked for their diffs as they were made.
        await inspector.settle()
        await Task.yield()
        draw()
        let loaded = clock.now - start
        inspector.disappeared()
        window.contentView = nil
        window.close()
        func ms(_ d: Duration) -> Double {
            Double(d.components.seconds) * 1000 + Double(d.components.attoseconds) / 1e15
        }
        return (ms(first), ms(loaded))
    }

    /// A file's diff as the host sends it: two hunks of Rust with their classes.
    static func lines() -> [DiffLine] {
        let rust = DiffSyntax.language("a.rs")
        func line(_ k: DiffKind, _ t: String, o: Int? = nil, n: Int? = nil) -> DiffLine {
            DiffLine(k, t, o: o, n: n, c: rust.map { runs(t, $0) })
        }
        var out = [DiffLine(.meta, "--- a/f.rs"), DiffLine(.meta, "+++ b/f.rs")]
        for (h, at) in [40, 120].enumerated() {
            out.append(DiffLine(.hunk, "@@ -\(at),12 +\(at),18 @@ impl Lexer {"))
            var o = at
            var n = at
            for i in 0..<12 {
                if i % 4 == 2 {
                    out.append(line(.del, "        let tok = self.next_\(h)_\(i)()?;", o: o))
                    o += 1
                    out.append(
                        line(.add, "        let tok = self.scan_\(h)_\(i)()?; // peek", n: n))
                    n += 1
                    out.append(
                        line(.add, "        self.buf.push_back(tok.clone()); // keep it", n: n))
                    n += 1
                } else {
                    out.append(
                        line(
                            .ctx, "        if self.pos < self.src.len() { return None; }", o: o,
                            n: n))
                    o += 1
                    n += 1
                }
            }
        }
        return out
    }

    /// A line's classes as runs over its UTF-8 bytes, as `low_view::highlight` sends them.
    static func runs(_ text: String, _ lang: DiffSyntax.Language) -> [DiffRun] {
        var out: [DiffRun] = []
        var at = 0
        for token in DiffSyntax.tokens(text, lang) {
            if token.range.lowerBound > at { out.append(DiffRun(token.range.lowerBound - at)) }
            out.append(DiffRun(token.range.count, tok(token.cls)))
            at = token.range.upperBound
        }
        let end = text.utf8.count
        if end > at { out.append(DiffRun(end - at)) }
        return out
    }

    private static func tok(_ cls: DiffSyntax.Class) -> Tok? {
        switch cls {
        case .plain: nil
        case .keyword: .keyword
        case .string: .string
        case .number: .number
        case .type: .type
        case .func: .func
        case .comment: .comment
        case .punct: .punct
        }
    }
}
