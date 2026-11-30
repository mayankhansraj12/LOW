import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// The transcript in a window and in images: every block draws in each palette and
/// density; only rows near the view are laid out; the view follows the end as 7.6 says;
/// streamed text is drawn at most 30 times a second.
@MainActor
@Suite("The transcript drawn")
struct TranscriptViewTests {
    /// A session with a block of every kind, a group, a failed card and a long message.
    func everyKind() -> SessionModel {
        let session = SessionModel(id: "s", client: FakeHost(), env: .testing())
        func tool(_ i: Int, _ title: String, ok: Bool = true, text: String = "out") -> Cell {
            Cell(
                index: i, version: 1, kind: .tool, title: title, text: text,
                summary: ToolSummary(
                    ok: ok, title: title, detail: ok ? nil : "exit 101", tokens: 300))
        }
        let long = (1...14).map { "line \($0)" }.joined(separator: "\n")
        session.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: 14,
                cells: [
                    Cell(index: 0, version: 1, kind: .user, text: long, item: 1),
                    Cell(
                        index: 1, version: 1, kind: .thinking, text: "Look first.", elapsedMs: 1400),
                    tool(2, "read a.rs"), tool(3, "grep peek"),
                    tool(4, "bash cargo test", ok: false, text: "test result: FAILED\n"),
                    Cell(
                        index: 5, version: 1, kind: .assistant,
                        blocks: [
                            Block(.heading(level: 2), [Span("Done")]),
                            Block(
                                .paragraph,
                                [Span("See "), Span("docs", .link, href: "https://x.org")]),
                            Block(
                                .code(lang: "rust"), [Span("let", c: .keyword), Span(" x = 1;")]),
                        ]),
                    Cell(index: 6, version: 1, kind: .notice, level: .info, text: "attached @a.rs"),
                    Cell(index: 7, version: 1, kind: .notice, level: .warn, text: "careful"),
                    Cell(index: 8, version: 1, kind: .notice, level: .error, text: "it failed"),
                    Cell(
                        index: 9, version: 1, kind: .report, title: "Context", text: "1879 of 32768"
                    ),
                    Cell(index: 10, version: 1, kind: .divider, text: "rewound"),
                    Cell(
                        index: 11, version: 1, kind: .tool, title: "bash sleep 9", text: "zz",
                        streaming: true),
                    Cell(
                        index: 12, version: 1, kind: .notice, level: .error,
                        text: "Usage limit reached. Review your plan or app limit in ChatGPT "
                            + "settings: https://chatgpt.com/settings/usage"),
                    Cell(
                        index: 13, version: 1, kind: .notice, level: .warn,
                        text: "Manage usage at https://chatgpt.com/settings/usage"),
                ],
                status: Status(busy: true, model: "local/m")))
        session.transcript.toggle(group: 2)
        return session
    }

    @Test("the session keys: ⌃T, ⌃O, ⇧⌘C always; End, ⌘↓, ⌥↑, ⌥↓ not over typed text")
    func sessionKeys() {
        let keymap = Keymap()
        let free = ApprovalKeyContext()
        let typing = ApprovalKeyContext(composerFocused: true, composerHasText: true)
        let dialog = ApprovalKeyContext(dialogOpen: true)
        let chords: [(KeyChord, SessionRequest)] = [
            (KeyChord(.character("t"), .control), .toggleReasoning),
            (KeyChord(.character("o"), .control), .toggleLastTool),
            (KeyChord(.character("c"), [.shift, .command]), .copyReply),
            (KeyChord(.end), .latest),
            (KeyChord(.down, .command), .latest),
            (KeyChord(.up, .option), .previousUserMessage),
            (KeyChord(.down, .option), .nextUserMessage),
        ]
        for (chord, request) in chords {
            #expect(SessionKeys.request(chord, keymap: keymap, context: free) == request)
            #expect(SessionKeys.request(chord, keymap: keymap, context: dialog) == nil)
        }
        #expect(
            SessionKeys.request(chords[0].0, keymap: keymap, context: typing) == .toggleReasoning)
        #expect(SessionKeys.request(KeyChord(.end), keymap: keymap, context: typing) == nil)
        #expect(
            SessionKeys.request(KeyChord(.up, .option), keymap: keymap, context: typing) == nil)
        // An empty composer with focus is not typing.
        let empty = ApprovalKeyContext(composerFocused: true)
        #expect(SessionKeys.request(KeyChord(.end), keymap: keymap, context: empty) == .latest)
        #expect(
            SessionKeys.request(KeyChord(.character("t")), keymap: keymap, context: free) == nil)
        // The user's own chord replaces the default, and ⌘↓ with it.
        let bound = Keymap([KeyBinding(action: "transcript.latest", chord: "ctrl+l")])
        #expect(SessionKeys.request(KeyChord(.end), keymap: bound, context: free) == nil)
        #expect(SessionKeys.request(KeyChord(.down, .command), keymap: bound, context: free) == nil)
        #expect(
            SessionKeys.request(KeyChord(.character("l"), .control), keymap: bound, context: free)
                == .latest)
        // ⇧⌘I attaches an image, over typed text too; `queued.send_now` only once bound.
        let attach = KeyChord(.character("i"), [.shift, .command])
        #expect(SessionKeys.request(attach, keymap: keymap, context: typing) == .attachFiles)
        let sendNow = KeyChord(.enter, [.option, .command])
        #expect(SessionKeys.request(sendNow, keymap: keymap, context: free) == nil)
        let steer = Keymap([KeyBinding(action: "queued.send_now", chord: "cmd+alt+enter")])
        #expect(SessionKeys.request(sendNow, keymap: steer, context: typing) == .sendQueuedNow)
    }

    @Test("a tool card's foot says how long the whole output is and how much is shown")
    func toolFoot() {
        #expect(ToolCard.tail(60, of: 212) == "212 lines · the last 60 shown")
        #expect(ToolCard.tail(1240, of: 12_000) == "12,000 lines · the last 1,240 shown")
        #expect(ToolCard.tail(60) == "The last 60 lines shown")
        #expect(ToolCard.tail(60, of: 60) == "The last 60 lines shown")
    }

    @Test("every block draws in the four palettes and both densities")
    func palettes() throws {
        let tools = try TranscriptReplay("chat_tools_approval", id: TranscriptReplay.tools)
        // The edit's card is open: its diff is drawn in the diff view.
        tools.transcript.setOpen(try #require(tools.transcript.cell(at: 4)), true)
        let models = [
            everyKind().transcript, tools.transcript,
            try TranscriptReplay("chat_basic", id: TranscriptReplay.basic).transcript,
        ]
        for name in Palette.builtinNames {
            for density in [Density.comfortable, .compact] {
                let look = try #require(Look(theme: name, density: density))
                for model in models {
                    #expect(
                        rendersContent(TranscriptColumn(model: model).look(look)),
                        "\(name) \(density)")
                }
            }
        }
        let fresh = try TranscriptReplay(
            "chat_tools_approval", id: TranscriptReplay.tools, through: 0)
        #expect(rendersContent(TranscriptView(model: fresh.transcript).frame(height: 500)))
        #expect(rendersContent(JumpPillButton(pill: .approval) {}.padding(20), width: 240))
        // A code block of more than 40 lines shows its first 24 and "Show all".
        #expect(CodeBlockView.isLong(41) && !CodeBlockView.isLong(40))
        #expect(CodeBlockView.showAll(132) == "Show all 132 lines")
    }

    @Test("with 10,000 cells, only the rows near the view are laid out")
    func windowed() {
        let session = SessionModel(id: "s", client: FakeHost(), env: .testing())
        let cells = (0..<10_000).map { i in
            Cell(index: i, version: 1, kind: .notice, level: .info, text: "notice \(i)")
        }
        session.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: cells.count, cells: cells,
                status: Status(model: "m")))
        let probe = TranscriptProbe()
        let height: CGFloat = 600
        let hosted = HostedView(
            TranscriptView(model: session.transcript).environment(\.transcriptProbe, probe),
            height: height)
        defer { hosted.close() }
        hosted.pump(20)
        let look = Look()
        // A notice is a line of `small` with `block_gap` above it.
        let row = look.lineHeight(.small) + look.size.blockGap
        let inView = Int((height / row).rounded(.up))
        // In view, and one screen above and below (10.2).
        let bound = 3 * inView
        #expect(probe.live.contains(9_999))
        #expect(probe.live.count <= bound, "\(probe.live.count) laid out, \(inView) in view")
        print(
            "[transcript] 10,000 cells: \(probe.live.count) rows laid out at the end, \(inView) in view"
        )

        // Scroll a long way up: still only what is near.
        probe.resetPeak()
        hosted.wheel(Int32(height), times: 30)
        hosted.pump(20)
        #expect(!probe.live.contains(9_999))
        #expect(!probe.live.contains(0))
        #expect(probe.live.count <= bound, "\(probe.live.count) laid out")
        #expect(probe.peak <= bound + inView, "peak \(probe.peak)")
        print("[transcript] after scrolling: \(probe.live.count) laid out, peak \(probe.peak)")
        #expect(!session.transcript.follow.following)
    }

    @Test("the first two retries are silent; an error's first line is its title")
    func calmNotices() {
        #expect(NoticeView.isSilentRetry("overloaded; retrying in 2s (1/3)"))
        #expect(NoticeView.isSilentRetry("overloaded; retrying in 4s (2/3)"))
        #expect(!NoticeView.isSilentRetry("overloaded; retrying in 8s (3/3)"))
        #expect(!NoticeView.isSilentRetry("careful"))
        #expect(NoticeView.titleAndText("it failed") == ("it failed", ""))
        #expect(
            NoticeView.titleAndText("Model ran out of memory\nTry a smaller one.\n")
                == ("Model ran out of memory", "Try a smaller one."))
    }

    /// Plan-design-pass 2.1 #4: the transcript stops repeating itself, steps cluster, one
    /// counting convention.
    @Test("steps cluster 2 apart, a turn opens 32 [20] above it; a waiting step says no live")
    func stepRhythm() {
        #expect(Look().size.stepGap == 2)
        #expect(Look().size.turnGap == 32)
        #expect(Look(density: .compact).size.turnGap == 20)
        func step(_ state: TraceStepState) -> TraceStep {
            TraceStep(
                narration: nil, cells: [1, 2], title: "Edited tests/parser.rs", actions: 2,
                elapsedMs: 8000, state: state)
        }
        #expect(StepLine.meta(step(.done)) == "2 actions · 0:08")
        // No plan chip on the live step: the shelf says "Step 4 of 5".
        #expect(StepLine.meta(step(.live)) == "live")
        // Waiting: the diamond and the card below say it.
        #expect(StepLine.meta(step(.waiting)) == "")
        // A compaction is a seam, not a loose line.
        #expect(NoticeView.isCompaction("Compacted 41.2K → 12.8K tokens."))
        #expect(NoticeView.isCompaction("Context compacted: 41.2K → 12.8K tokens"))
        #expect(!NoticeView.isCompaction("Memory reloaded"))
    }

    @Test("the follow machine's limits are the [limits] tokens")
    func followLimits() {
        #expect(FollowState.threshold == Double(Tokens.Limits.followThreshold))
        #expect(FollowState.pillDistance == Double(Tokens.Limits.pillDistance))
        #expect(abs(FollowState.pillViewFraction - Double(Tokens.Limits.pillViewFrac)) < 1e-6)
    }

    @Test("the view follows the end, stops on an upward scroll, keeps its place, jumps back")
    func following() throws {
        let replay = try TranscriptReplay(
            "chat_tools_approval", id: TranscriptReplay.tools, through: 2)
        let t = replay.transcript
        let hosted = HostedView(TranscriptView(model: t), width: 700, height: 200)
        defer { hosted.close() }
        hosted.pump()
        // Through the answered question: nothing waits.
        replay.play(through: 8)
        #expect(hosted.wait { hosted.distanceFromEnd <= 1 }, "\(hosted.distanceFromEnd)")
        #expect(t.follow.following)

        hosted.wheel(50, times: 2)
        #expect(!t.follow.following)
        // Paused near the end: no pill (4.2).
        #expect(t.pill == nil)
        #expect(hosted.distanceFromEnd > 50, "\(hosted.distanceFromEnd)")

        // New content and an approval arrive below: what the user reads stays put.
        let offset = hosted.offset
        replay.play(through: 14)
        hosted.pump()
        #expect(abs(hosted.offset - offset) <= 1, "\(offset) → \(hosted.offset)")
        #expect(t.pill == .approval)

        // Scrolling back down to the end follows again.
        hosted.wheel(-400, times: 4)
        #expect(t.follow.following)
        #expect(t.pill == nil)

        // Away again; then a message is sent: back to the end, following.
        hosted.wheel(50, times: 2)
        #expect(!t.follow.following)
        replay.play()
        t.didSend()
        #expect(hosted.wait { hosted.distanceFromEnd <= 1 }, "\(hosted.distanceFromEnd)")
        #expect(t.follow.following)

        // While following, text that streams keeps the end in view.
        var seq = replay.session.seq
        for _ in 0..<20 {
            seq += 1
            replay.session.apply(
                SessionUpdate(
                    id: TranscriptReplay.tools, seq: seq,
                    cells: [
                        .blocks(
                            index: 9, version: 100 + seq, from: 7,
                            blocks: [Block(.paragraph, [Span("more\nand more")])], textLen: 900,
                            streaming: true)
                    ]))
            hosted.pump(1)
        }
        #expect(hosted.wait { hosted.distanceFromEnd <= 1 }, "\(hosted.distanceFromEnd)")
    }

    @Test("the view glides: it follows a stream, a jump glides or fades, a scroll up wins")
    func glides() throws {
        let session = mixedHeights()
        let t = session.transcript
        let hosted = HostedView(
            TranscriptView(model: t).environment(\.transcriptGlidesAnyway, true), height: 600,
            onScreen: true)
        defer { hosted.close() }
        hosted.pump(20)
        // Where the window draws, animations run; where it does not (a test host without a
        // screen), completions never come and the fallbacks land each glide.
        print("[transcript] glide test window drawing: \(hosted.isDrawing)")
        #expect(hosted.wait { hosted.distanceFromEnd <= 1 }, "\(hosted.distanceFromEnd)")

        // A stream grows the last cell: the follow glide reaches each new end, and the
        // offsets it passes through change smoothly (no single step of a whole growth).
        var seq = session.seq
        var offsets: [CGFloat] = []
        for i in 0..<12 {
            seq += 1
            let text = (0...(i * 3)).map { "streamed line \($0)" }.joined(separator: "\n")
            session.apply(
                SessionUpdate(
                    id: session.id, seq: seq,
                    cells: [
                        .put(
                            Cell(
                                index: 399, version: 10 + seq, kind: .user, text: text,
                                item: ItemID(399)))
                    ]))
            for _ in 0..<3 {
                hosted.pump(1)
                offsets.append(hosted.offset)
            }
        }
        #expect(hosted.wait { hosted.distanceFromEnd <= 1 }, "\(hosted.distanceFromEnd)")
        #expect(t.follow.following)
        #expect(offsets == offsets.sorted(), "the view only moves down while it follows")

        // Up a little: a jump glides back.
        hosted.wheel(400, times: 2)
        #expect(!t.follow.following)
        t.jumpToLatest()
        #expect(t.pill == nil)
        #expect(hosted.wait { hosted.distanceFromEnd <= 1 }, "\(hosted.distanceFromEnd)")
        #expect(t.follow.following)
        #expect(hosted.wait(1) { !t.follow.gliding })

        // A long way up: the jump fades through and lands at the end.
        hosted.wheel(4000, times: 10)
        #expect(t.pill != nil)
        t.jumpToLatest()
        #expect(hosted.wait(3) { hosted.distanceFromEnd <= 1 }, "\(hosted.distanceFromEnd)")
        #expect(hosted.wait(1) { !t.follow.gliding })

        // Scrolling up while it follows a stream: the view stays where the user took it.
        seq += 1
        session.apply(
            SessionUpdate(
                id: session.id, seq: seq,
                cells: [
                    .put(
                        Cell(
                            index: 399, version: 100 + seq, kind: .user,
                            text: (0...120).map { "more \($0)" }.joined(separator: "\n"),
                            item: ItemID(399)))
                ]))
        hosted.pump(2)
        hosted.wheel(300, times: 2)
        #expect(!t.follow.following)
        let held = hosted.offset
        hosted.pump(60)
        #expect(!t.follow.following)
        #expect(abs(hosted.offset - held) <= 1, "\(held) → \(hosted.offset)")
    }

    /// 400 rows whose heights differ a lot: one-line notices and user messages of up to
    /// 30 lines, so the lazy stack's estimates for rows it has not laid out are wrong.
    func mixedHeights() -> SessionModel {
        let session = SessionModel(id: "s", client: FakeHost(), env: .testing())
        let cells = (0..<400).map { (i: Int) -> Cell in
            guard i % 3 == 0 else {
                return Cell(index: i, version: 1, kind: .notice, level: .info, text: "notice \(i)")
            }
            let lines: [String] = (0...(i * 7 % 30)).map { "line \($0) of \(i)" }
            return Cell(
                index: i, version: 1, kind: .user, text: lines.joined(separator: "\n"),
                item: ItemID(i))
        }
        session.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: cells.count, cells: cells,
                status: Status(model: "m")))
        return session
    }

    @Test("from the top of a long transcript, the pill lands at the true end and follows")
    func jumpFromTop() {
        jump(reader: false)
    }

    @Test("on macOS 14's path too, the pill lands at the true end")
    func jumpFromTopByRow() {
        jump(reader: true)
    }

    func jump(reader: Bool) {
        let session = mixedHeights()
        let t = session.transcript
        let probe = TranscriptProbe()
        let hosted = HostedView(
            TranscriptView(model: t).environment(\.transcriptProbe, probe)
                .environment(\.transcriptScrollsByRow, reader), height: 600)
        defer { hosted.close() }
        hosted.pump(20)
        // A long way up, past rows the stack has never laid out.
        for _ in 0..<12 {
            hosted.wheel(4000, times: 10)
            if hosted.offset <= 1 { break }
        }
        #expect(!t.follow.following)
        #expect(t.pill == .scrolledUp)
        #expect(!probe.live.contains(399))

        // The pill: the same as End and ⌘↓.
        t.jumpToLatest()
        #expect(
            hosted.wait(3) { hosted.distanceFromEnd <= 1 && probe.live.contains(399) },
            "\(hosted.distanceFromEnd) from the end")
        hosted.pump(10)
        #expect(hosted.distanceFromEnd <= 1, "\(hosted.distanceFromEnd) from the end")
        #expect(t.follow.following)
        #expect(t.pill == nil)

        // Away and back by the menu's "Jump to Latest", which only tells the model.
        hosted.wheel(300, times: 3)
        #expect(!t.follow.following)
        t.jumpToLatest()
        #expect(hosted.wait(3) { hosted.distanceFromEnd <= 1 }, "\(hosted.distanceFromEnd)")
        #expect(t.pill == nil)
    }

    @Test("streamed text is drawn at most 30 times a second")
    func streamRate() throws {
        var env = AppEnvironment.testing()
        env.clock = SystemClock()
        let session = SessionModel(id: "s", client: FakeHost(), env: env)
        session.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: 2,
                cells: [
                    Cell(index: 0, version: 1, kind: .user, text: "Go"),
                    Cell(
                        index: 1, version: 1, kind: .assistant,
                        blocks: [Block(.paragraph, [Span("Start")])], streaming: true),
                ],
                status: Status(busy: true, model: "m")))
        let probe = TranscriptProbe()
        let hosted = HostedView(
            TranscriptView(model: session.transcript).environment(\.transcriptProbe, probe))
        defer { hosted.close() }
        hosted.pump()
        let before = probe.draws[1, default: 0]
        let start = Date()
        var seq = 0
        var text = "Start"
        // A host that sends a delta every 4 ms, far faster than 30 a second.
        while Date().timeIntervalSince(start) < 1 {
            seq += 1
            text += " word"
            session.apply(
                SessionUpdate(
                    id: "s", seq: seq,
                    cells: [
                        .blocks(
                            index: 1, version: seq + 1, from: 0,
                            blocks: [Block(.paragraph, [Span(text)])], textLen: text.utf8.count,
                            streaming: true)
                    ]))
            RunLoop.main.run(until: Date().addingTimeInterval(0.004))
        }
        let elapsed = Date().timeIntervalSince(start)
        hosted.pump(10)
        let draws = probe.draws[1, default: 0] - before
        print(
            "[transcript] \(seq) deltas in \(String(format: "%.2f", elapsed)) s: the reply was "
                + "drawn \(draws) times")
        #expect(seq > 40, "the host side sent \(seq) deltas")
        #expect(Double(draws) <= elapsed * 30 + 3, "\(draws) draws in \(elapsed) s")
        #expect(draws >= 2 && draws < seq)
    }

    @Test("going back to a session kept in memory does not cut its markdown again")
    func switchBack() async throws {
        let session = SessionModel(id: "s", client: FakeHost(), env: .testing())
        let reply = (1...6).map { "## Part \($0)\n\nIt reads **numbers** and `signs`." }
        let cells = (0..<12).map { i -> Cell in
            i % 2 == 0
                ? Cell(index: i, version: 1, kind: .user, text: "Question \(i)", item: ItemID(i))
                : Cell(
                    index: i, version: 1, kind: .assistant,
                    blocks: reply.flatMap { md in
                        md.components(separatedBy: "\n\n").map {
                            $0.hasPrefix("## ")
                                ? Block(.heading(level: 2), [Span(String($0.dropFirst(3)))])
                                : Block(.paragraph, [Span($0)])
                        }
                    })
        }
        let state = SessionState(
            id: "s", cwd: "/p", totalCells: cells.count, cells: cells, status: Status(model: "m"))
        session.reset(state)
        let probe = TranscriptProbe()
        // Shown, then another session in its place (the view goes), then back: the store
        // kept the model and attaching again hands it the same state.
        for _ in 0..<2 {
            let hosted = HostedView(
                TranscriptView(model: session.transcript).environment(\.transcriptProbe, probe))
            hosted.pump(10)
            hosted.close()
            await session.detach()
            session.reset(state)
        }
        #expect(probe.renders > 0)
        #expect(probe.reparsed == 0, "\(probe.reparsed) of \(probe.renders) cut again")
    }

}
