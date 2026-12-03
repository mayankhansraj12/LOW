import AppKit
import Foundation
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// The sub-agent sheet on the Mac (ui-spec 6.18; the plan for seamless history, 5.3), on
/// `tests/fixtures/bridge/agents.jsonl`: a batch of four in turn 6 of the session
/// "20261202-1405-p2m8xd", `toolu_02` ("Check the lexer tests") live, attached as the reply
/// to request 4 has it; and on the agents mockup screen for the chat's lines.
@MainActor
@Suite("The sub-agent sheet: its outline, its words, opening, closing, drawing, following")
struct AgentSheetViewTests {
    static let parent: SessionID = "20261202-1405-p2m8xd"
    /// `toolu_02`'s own session: live.
    static let live: SessionID = "20261202-1412-k3f9aq"
    static let project: ProjectID = "5c1e0a9f3b7d"
    /// A few seconds after the fixture's batch started.
    static let now = Date(timeIntervalSince1970: 1_796_217_165)

    /// The app on a fake host with the fixture's session attached (not selected) and its
    /// updates up to `seq` applied; `session.agent_attach` answers as the fixture does.
    @MainActor struct Harness {
        let host: FakeHost
        let app: AppModel
        let session: SessionModel

        /// The sheet on `call` of the fixture's session, its attach answered.
        func open(_ call: String) async throws -> AgentSheetModel {
            let sheet = try #require(app.openAgentSheet(call, in: AgentSheetViewTests.parent))
            await sheet.settle()
            return sheet
        }
    }

    static func harness(through seq: Int = 43, look: Look? = nil) async throws -> Harness {
        let fixture = try Fixture.named("agents")
        var state: SessionState?
        var updates: [SessionUpdate] = []
        var asked: [Int: String] = [:]
        var answers: [String: AgentAttached] = [:]
        for line in fixture.lines {
            if line.isRequest, line.method == "session.agent_attach", let id = line.id {
                asked[id] = line.message["params"]?["call"]?.stringValue
            } else if line.isNotification, line.method == "session.update" {
                updates.append(try #require(line.message["params"]).decode(SessionUpdate.self))
            } else if line.isReply, let id = line.id, let result = line.message["result"] {
                if id == 1 { state = try result.decode(SessionState.self) }
                if let call = asked[id], answers[call] == nil {
                    answers[call] = try result.decode(AgentAttached.self)
                }
            }
        }
        let host = FakeHost()
        host.reply(RPC.SessionAttach.self, with: try #require(state))
        host.reply(RPC.SessionDetach.self, with: Empty())
        host.reply(RPC.SessionOp.self, with: Empty())
        let known = answers
        host.on(RPC.SessionAgentAttach.self) { params in
            guard let answer = known[params.call] else {
                throw RPCError(.badParams, "\(params.call) is no sub-agent of this session")
            }
            return answer
        }
        let app = AppModel(client: host, env: .testing(now: now))
        app.sessions.markOpened(parent)
        let session = try await app.sessions.show(parent, project: project)
        app.apply(updates.filter { $0.seq <= seq }.map { .session($0) })
        return Harness(host: host, app: app, session: session)
    }

    /// An assistant cell of `paragraphs` paragraphs, streaming.
    static func reply(_ index: Int, paragraphs: Int, version: Int) -> Cell {
        Cell(
            index: index, version: version, kind: .assistant, textLen: paragraphs * 24,
            blocks: (0..<paragraphs).map { Block(.paragraph, [Span("streamed line \($0) of it")]) },
            streaming: true)
    }

    /// The sheet over a window's content, as the workspace mounts it.
    static func overlaid(
        _ app: AppModel, look: Look = Look(), keys: AgentSheetKeys? = nil,
        @ViewBuilder content: () -> some View = { Color.clear }
    ) -> some View {
        content()
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .modifier(AgentSheetOverlay(app: app, keys: keys ?? AgentSheetKeys()))
            .lowRoot(look)
            .environment(\.systemReduceMotionPin, false)
    }

    // MARK: The outline and the words

    @Test("the sheet's outline is outline-agent-sheet.txt, the dialog alone")
    func outline() async throws {
        let h = try await Self.harness()
        let sheet = try await h.open("toolu_02")
        #expect(sheet.phase == .live)
        let have = ParityOutline.lines("agent-sheet", model: h.app, now: Self.now)
        if ProcessInfo.processInfo.environment["LOW_OUTLINE"] == "print" {
            print("== agent-sheet\n" + have.map(\.description).joined(separator: "\n"))
        }
        #expect(have.allSatisfy { ParityOutline.roles.contains($0.role) && !$0.name.isEmpty })
        let want = ParityOutline.forMac(try OutlineTests.expected("agent-sheet"))
        #expect(have.map(\.description) == want)
        // Closed, the window's own outline is back.
        h.app.closeAgentSheet()
        let after = ParityOutline.lines("agent-sheet", model: h.app, now: Self.now)
        #expect(after.first?.role != "dialog")
    }

    @Test("the sheet's other states: never started, its log gone, a finished one from its log")
    func otherOutlines() async throws {
        let h = try await Self.harness(through: 47)
        // Stopped while queued: never started; no transcript, no Stop.
        let sheet = try await h.open("toolu_04")
        #expect(sheet.phase == .notStarted)
        var lines = ParityOutline.lines("agent-sheet", model: h.app, now: Self.now)
            .map(\.description)
        #expect(lines.first == "dialog Sub-agent: Summarise the open issues")
        #expect(!lines.contains { $0.contains("Sub-agent conversation") })
        #expect(!lines.contains("  button Stop this sub-agent"))
        // ‹ › to the third: its log was removed, "Show in chat" in the body and the foot.
        sheet.previous()
        await sheet.settle()
        #expect(sheet.call == "toolu_03" && sheet.phase == .missing)
        lines = ParityOutline.lines("agent-sheet", model: h.app, now: Self.now).map(\.description)
        #expect(lines.filter { $0 == "  button Show in chat" }.count == 2)
        #expect(!lines.contains("  button Open log"))
        // The first: finished, its conversation read from its log.
        sheet.show("toolu_01")
        await sheet.settle()
        #expect(sheet.phase == .ended)
        lines = ParityOutline.lines("agent-sheet", model: h.app, now: Self.now).map(\.description)
        #expect(lines.contains("  list Sub-agent conversation"))
        #expect(lines.contains("  button Open log"))
        #expect(!lines.contains("  button Stop this sub-agent"))
    }

    @Test("the head draws agents.json's words: the dialog's name and value, the chip, the lines")
    func headWords() throws {
        let url = OutlineTests.ui.appendingPathComponent("agents.json")
        let json = try #require(
            try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        let nowMs = try #require(json["now_ms"] as? Int)
        let cases = try #require(json["sheets"] as? [[String: Any]])
        #expect(cases.count >= 10)
        for c in cases {
            let name = c["name"] as? String ?? "?"
            let nodeData = try JSONSerialization.data(withJSONObject: try #require(c["node"]))
            let node = try JSONDecoder().decode(AgentView.self, from: nodeData)
            let words = try #require(c["words"] as? [String: Any])
            let head = AgentSheetWords.head(node, model: c["model"] as? String, nowMs: nowMs)
            let d = AgentSheetView.descriptor(head)
            #expect(d.role == .dialog, "\(name)")
            #expect(d.name == "Sub-agent: " + (words["title"] as? String ?? ""), "\(name)")
            #expect(d.value == words["value"] as? String, "\(name)")
            #expect(head.chip.label == words["chip_label"] as? String, "\(name)")
            #expect(head.line() == words["line"] as? String, "\(name)")
            #expect(head.line(narrow: true) == words["narrow"] as? String, "\(name)")
            #expect(head.foot == words["foot"] as? String, "\(name)")
            // The chip's glyph is its status glyph's (6.18's table), its words the state.
            let (_, glyph, _) = AgentSheetView.chip(head.chip)
            let expected: Glyph =
                switch head.chip {
                case .live: .ringDot
                case .queued: .clock
                case .needsApproval: .diamondFilled
                case .done: .check
                case .failed: .cross
                case .stopped: .dash
                }
            #expect(glyph == expected, "\(name)")
        }
        #expect(AgentSheetView.chip(.live).0 == .accent)
        #expect(AgentSheetView.chip(.needsApproval).0 == .warn)
        #expect(AgentSheetView.chip(.done).0 == .quiet)
    }

    @Test("its size: 840 by 820 in a large window, 64 less than a small one, 32 below 640")
    func size() {
        #expect(
            AgentSheetView.size(window: CGSize(width: 1400, height: 1000))
                == CGSize(width: 840, height: 820))
        #expect(
            AgentSheetView.size(window: CGSize(width: 800, height: 700))
                == CGSize(width: 736, height: 636))
        #expect(
            AgentSheetView.size(window: CGSize(width: 600, height: 900))
                == CGSize(width: 568, height: 820))
        #expect(
            AgentSheetView.size(window: CGSize(width: 600, height: 500))
                == CGSize(width: 568, height: 468))
    }

    @Test("its keys: Esc, [ ], S, C, L, End and ⌘↓; text being typed keeps all but Esc")
    func keys() {
        let keymap = Keymap()
        func effect(_ chord: KeyChord, typing: Bool = false) -> AgentSheetKeys.Effect? {
            AgentSheetKeys.effect(of: chord, typing: typing, keymap: keymap)
        }
        #expect(effect(KeyChord(.escape)) == .close)
        #expect(effect(KeyChord(.escape), typing: true) == .close)
        #expect(effect(KeyChord(.character("["))) == .previous)
        #expect(effect(KeyChord(.character("]"))) == .next)
        #expect(effect(KeyChord(.character("["), [.shift])) == nil)
        #expect(effect(KeyChord(.character("s"))) == .stop)
        #expect(effect(KeyChord(.character("s"), [.shift])) == .stop)
        #expect(effect(KeyChord(.character("c"))) == .chat)
        #expect(effect(KeyChord(.character("l"))) == .log)
        #expect(effect(KeyChord(.character("c"), [.command])) == nil)
        #expect(effect(KeyChord(.end)) == .latest)
        #expect(effect(KeyChord(.down, [.command])) == .latest)
        #expect(effect(KeyChord(.character("s")), typing: true) == nil)
        #expect(effect(KeyChord(.character("x"))) == nil)
        // The local keys are chords.json's spellings.
        #expect(AgentSheetKeys.previousKey == KeyChord(wire: "["))
        #expect(AgentSheetKeys.nextKey == KeyChord(wire: "]"))
        #expect(AgentSheetKeys.transcriptKey == KeyChord(wire: "T"))
    }

    @Test("the keys step through the turn, stop it, and close the sheet")
    func keysAct() async throws {
        let h = try await Self.harness()
        let keys = AgentSheetKeys()
        keys.app = h.app
        let sheet = try await h.open("toolu_02")
        #expect(sheet.positionWords == "2 of 4")
        #expect(keys.perform(.next))
        await sheet.settle()
        #expect(sheet.call == "toolu_03")
        #expect(keys.perform(.previous))
        await sheet.settle()
        #expect(sheet.call == "toolu_02")
        #expect(keys.perform(.stop))
        await h.session.agents.settle()
        let ops = h.host.params(of: "session.op").compactMap { $0["op"]?["type"]?.stringValue }
        #expect(ops.contains("stop_agent"))
        #expect(keys.perform(.latest))
        #expect(keys.perform(.close))
        #expect(h.app.agentSheet == nil)
        #expect(!keys.perform(.close), "nothing open")
    }

    @Test("a guest transcript: its list's name, no handles' items, no rewind, no new session")
    func guest() async throws {
        let h = try await Self.harness()
        let sheet = try await h.open("toolu_02")
        let t = try #require(sheet.transcript)
        #expect(t.isGuest)
        #expect(TranscriptView.list(t).name == "Sub-agent conversation")
        #expect(TranscriptView.list(h.session.transcript).name == A11y.conversation)
        let user = try #require(t.cells.first)
        #expect(BlockMenu.entries(t, user).isEmpty)
        #expect(!BlockMenu.entries(h.session.transcript, h.session.transcript.cells[0]).isEmpty)
        #expect(!t.showsNewSession)
        // Its rows open nothing in a sheet of their own.
        for row in t.rows { #expect(TranscriptView.agentCall(t, row) == nil) }
    }

    // MARK: Opening from the chat and the Agents tab

    @Test("a click on a sub-agent's line opens the sheet; its chevron opens the report")
    func lineOpens() async throws {
        let (app, session) = try await AgentsViewTests.agents()
        let t = session.transcript
        let batch = try #require(
            t.rows.compactMap { row -> TraceStep? in
                if case .step(let s) = row, s.agents == 2 { return s }
                return nil
            }.first)
        if !t.isOpen(step: batch) { t.toggle(step: batch) }
        let cell = try #require(t.cell(at: 2))
        #expect(t.agent(at: 2)?.call == "toolu_a1")
        #expect(!t.isOpen(cell))
        // The line alone, across a window of its own: its chevron at the right end.
        let node = try #require(t.agent(at: 2))
        let row = try #require(ToolRowInfo(t, cell, now: t.now()))
        let width: CGFloat = 600
        let height = app.look.size.toolRow
        let hosted = HostedView(
            AgentCellView(model: t, cell: cell, row: row, node: node)
                .frame(width: width, height: height, alignment: .top)
                .lowRoot(app.look),
            width: width, height: height, onScreen: true)
        defer { hosted.close() }
        await hosted.turn(10)
        // A window kept off the screen (`LOW_TEST_NO_DRAW`, a headless runner's) takes no
        // click: there the line's and the chevron's actions are run as the clicks run them.
        let clicks = hosted.window.isVisible
        if !clicks { print("[sheet] the window is off the screen: the clicks are not sent") }
        // The chevron: the report, and no sheet.
        if clicks {
            Self.click(hosted.window, at: NSPoint(x: width - 6, y: height / 2))
        } else {
            t.toggle(cell)
        }
        #expect(await hosted.until { t.isOpen(cell) }, "the chevron opened the report")
        #expect(app.agentSheet == nil)
        t.setOpen(cell, false)
        await hosted.turn(5)
        // The line: the sheet, on that sub-agent.
        if clicks {
            Self.click(hosted.window, at: NSPoint(x: 80, y: height / 2))
        } else {
            AgentCellView.open(t, cell, node.call)
        }
        #expect(await hosted.until { app.agentSheet != nil }, "the line opened the sheet")
        #expect(app.agentSheet?.call == "toolu_a1")
        #expect(!t.isOpen(cell), "the line does not open the report")
        app.closeAgentSheet()
        // The menu: Open transcript first, Show report once it ended.
        let titles = AgentCellView.menu(t, node, report: "four crates", cell: cell).compactMap {
            entry -> String? in
            if case .item(let item) = entry { return item.title }
            return nil
        }
        #expect(
            titles == [
                "Open transcript", "Show report", "Show in Agents", "Open log", "Copy report",
            ])
    }

    @Test("a sub-agent's own step: its line and Enter open the sheet; a batch's step folds")
    func stepOpens() async throws {
        let (app, session) = try await AgentsViewTests.agents()
        let t = session.transcript
        // Turn 6's batch is a step of four: its line folds or opens it, as any step's.
        let batch = try #require(
            t.rows.first {
                if case .step(let s) = $0 { return s.agents == 4 } else { return false }
            })
        #expect(TranscriptView.agentCall(t, batch) == nil)
        // A turn with one sub-agent: "Sub-agent · Map the parser".
        let end = Int(Self.now.timeIntervalSince1970 * 1000)
        let node = AgentView(
            call: "toolu_s1", cell: 12, turn: 7, title: "Map the parser", status: .done,
            steps: 3, actions: 3, tokensIn: 4_000, tokensOut: 90, startedMs: end - 9_000,
            endedMs: end)
        let report = "glob src/**/*.rs\n\nThe parser is in src/parser.rs."
        session.apply(
            SessionUpdate(
                id: session.id, seq: session.seq + 1,
                cells: [
                    .put(
                        Cell(
                            index: 11, version: 100, kind: .user, text: "Map the parser.",
                            item: ItemID(90))),
                    .put(
                        Cell(
                            index: 12, version: 101, kind: .tool, title: "task Map the parser",
                            text: report,
                            summary: ToolSummary(
                                ok: true, title: "task Map the parser", detail: "3 steps",
                                tokens: 4_000, elapsedMs: 9_000))),
                ], agents: [node]))
        let single = try #require(
            t.rows.first {
                if case .step(let s) = $0 { return s.task && s.agents == 1 } else { return false }
            },
            "\(t.rows)")
        #expect(TranscriptView.agentCall(t, single) == "toolu_s1")
        // Enter with focus on its row (the last, as the view follows).
        t.moveFocus(down: true)
        #expect(t.focus?.row == single.id)
        #expect(TranscriptView.activate(t))
        #expect(app.agentSheet?.call == "toolu_s1")
        app.closeAgentSheet()
    }

    // MARK: Drawing

    @Test("the sheet draws in the four palettes and both densities, live and ended")
    func draws() async throws {
        let h = try await Self.harness()
        let sheet = try await h.open("toolu_02")
        for name in ["low-dark", "low-light", "high-contrast", "mono"] {
            let palette = try #require(Palette.builtin[name])
            for density in [Density.comfortable, .compact] {
                let look = Look(palette: palette, density: density)
                let hosted = HostedView(
                    Self.overlaid(h.app, look: look), width: 1000, height: 900)
                await hosted.turn(10)
                let scroll = try #require(hosted.scrollView, "\(name) \(density)")
                // The body: the sheet less its head and foot.
                #expect(scroll.frame.width > 700 && scroll.frame.width <= 840, "\(name)")
                #expect(scroll.frame.height > 500, "\(name) \(density)")
                hosted.close()
                // Head and foot draw something besides their fill.
                let head = AgentSheetHeadView(sheet: sheet, nowMs: sheet.nowMs, narrow: false) {}
                    .lowRoot(look)
                #expect(rendersContent(head, width: 840), "\(name) \(density) head")
                let foot = AgentSheetFoot(sheet: sheet, nowMs: sheet.nowMs, wide: true)
                    .lowRoot(look)
                #expect(rendersContent(foot, width: 840), "\(name) \(density) foot")
            }
        }
        // Low-memory mode: opaque fills, no shadow (`floatingSurface`), "Loading".
        #expect(!Look(lowMemory: true).shadows)
        // A narrow window: the facts keep the model and the time; "Open log" in More.
        let narrow = HostedView(Self.overlaid(h.app), width: 600, height: 700)
        await narrow.turn(10)
        #expect((narrow.scrollView?.frame.width ?? 0) <= 568)
        narrow.close()
        sheet.show("toolu_01")
        await sheet.settle()
        #expect(sheet.phase == .ended)
        let ended = HostedView(Self.overlaid(h.app), width: 1000, height: 900)
        await ended.turn(10)
        #expect(ended.scrollView != nil)
        ended.close()
    }

    @Test("Esc, the scrim and the close button close it, and focus goes back to what had it")
    func closes() async throws {
        let h = try await Self.harness()
        let field = NSTextField(string: "")
        let keys = AgentSheetKeys()
        let hosted = HostedView(
            Self.overlaid(h.app, keys: keys) {
                VStack {
                    FieldHost(field: field).frame(width: 200, height: 24)
                    Spacer()
                }
            }, width: 1000, height: 900, onScreen: true)
        defer { hosted.close() }
        await hosted.turn(5)
        func focusOnField() -> Bool {
            let r = hosted.window.firstResponder
            return r === field || (r as? NSTextView)?.delegate === field
        }

        // Its keys are read in this window.
        #expect(keys.attachedWindow === hosted.window)
        // A window kept off the screen (`LOW_TEST_NO_DRAW`, a headless runner's) takes no
        // click: there the scrim's and the close button's action is run as their clicks run
        // it.
        let clicks = hosted.window.isVisible
        if !clicks { print("[sheet] the window is off the screen: the clicks are not sent") }
        for how in ["esc", "scrim", "close"] {
            hosted.window.makeFirstResponder(field)
            #expect(focusOnField(), "\(how): the field has focus")
            let sheet = try await h.open("toolu_02")
            // Past its arrival, while which it takes no click.
            await hosted.turn(40)
            #expect(h.app.agentSheet === sheet)
            #expect(keys.savedFocus === field, "\(how): the field is remembered")
            switch how {
            case "esc":
                // As the window's key monitor hands it over (a test process's own events
                // do not pass through the application's monitors).
                #expect(
                    keys.handle(
                        KeyChord(.escape), windowNumber: hosted.window.windowNumber,
                        typing: false))
            case "scrim" where clicks:
                // Inside the sheet, on its foot's words: it stays.
                Self.click(hosted.window, at: NSPoint(x: 400, y: 62))
                await hosted.turn(5)
                #expect(h.app.agentSheet === sheet, "a click inside the sheet")
                // Outside it, on the scrim.
                Self.click(hosted.window, at: NSPoint(x: 20, y: 450))
            case "close" where clicks:
                Self.click(
                    hosted.window, at: Self.closeButton(window: CGSize(width: 1000, height: 900)))
            default:
                h.app.closeAgentSheet()
            }
            #expect(await hosted.until { h.app.agentSheet == nil }, "\(how) closed it")
            #expect(!sheet.isOpen)
            #expect(await hosted.until { focusOnField() }, "\(how): focus came back")
        }
    }

    @Test("its transcript follows a stream, and its pill takes it back to the end")
    func follows() async throws {
        let h = try await Self.harness()
        let sheet = try await h.open("toolu_02")
        let t = try #require(sheet.transcript)
        let hosted = HostedView(Self.overlaid(h.app), width: 1000, height: 900, onScreen: true)
        defer { hosted.close() }
        await hosted.turn(10)
        var seq = 0
        for paragraphs in [10, 40, 90] {
            seq += 1
            h.app.apply([
                .session(
                    SessionUpdate(
                        id: Self.live, seq: seq,
                        cells: [.put(Self.reply(5, paragraphs: paragraphs, version: 10 + seq))]))
            ])
            #expect(t.cells.count == 6)
            #expect(await hosted.until(4) { abs(hosted.distanceFromEnd) <= 0.5 }, "\(paragraphs)")
            #expect(t.follow.following, "\(paragraphs)")
        }
        #expect(h.session.transcript.cells.count == 5, "the chat took none of it")
        // Up by the wheel: it stops following and the pill shows.
        for _ in 0..<12 where t.follow.following {
            hosted.wheel(300, times: 3)
            await hosted.turn(1)
        }
        #expect(!t.follow.following)
        #expect(t.pill != nil)
        // The pill's action.
        t.jumpToLatest()
        #expect(await hosted.until(4) { abs(hosted.distanceFromEnd) <= 0.5 && t.pill == nil })
        #expect(t.follow.following)
    }

    @Test("in the reduced tier and low-memory mode it arrives and leaves at once")
    func reduced() async throws {
        #expect(AgentSheetMotion.arrival(Look()) != nil)
        #expect(AgentSheetMotion.departure(Look()) != nil)
        for look in [Look(reduceMotion: true), Look(lowMemory: true)] {
            #expect(AgentSheetMotion.arrival(look) == nil)
            #expect(AgentSheetMotion.departure(look) == nil)
        }
        let h = try await Self.harness()
        let hosted = HostedView(
            Self.overlaid(h.app, look: Look(reduceMotion: true)), width: 1000, height: 900)
        defer { hosted.close() }
        await hosted.turn(2)
        _ = try await h.open("toolu_02")
        // One layout later the sheet stands where it ends up.
        hosted.pump(1)
        let scroll = try #require(hosted.scrollView)
        let frame = scroll.convert(scroll.bounds, to: nil)
        #expect(abs(frame.midX - 500) < 1, "\(frame)")
        #expect(scroll.frame.width > 700)
    }

    // MARK: Helpers

    /// Where the close button is, in the window's coordinates (from its bottom left): at
    /// the head's right, 16 in, level with its first line.
    static func closeButton(window: CGSize, look: Look = Look()) -> NSPoint {
        let size = AgentSheetView.size(window: window)
        let button = IconButton.side(.small, look: look)
        let first = max(button, look.lineHeight(.heading))
        let column = first + Tokens.Space.sp2 + look.lineHeight(.small)
        let head = look.scaled(AgentSheetView.headHeight)
        let fromTop = (window.height - size.height) / 2 + (head - column) / 2 + first / 2
        let right = (window.width + size.width) / 2
        return NSPoint(x: right - Tokens.Space.sp16 - button / 2, y: window.height - fromTop)
    }

    /// A click of the primary button at `point`, in the window's coordinates.
    static func click(_ window: NSWindow, at point: NSPoint) {
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            guard
                let event = NSEvent.mouseEvent(
                    with: type, location: point, modifierFlags: [],
                    timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: window.windowNumber, context: nil, eventNumber: 0,
                    clickCount: 1, pressure: 1)
            else { continue }
            window.sendEvent(event)
        }
    }
}

/// An AppKit text field in a SwiftUI view, for focus to go back to.
private struct FieldHost: NSViewRepresentable {
    let field: NSTextField

    func makeNSView(context: Context) -> NSTextField { field }
    func updateNSView(_ nsView: NSTextField, context: Context) {}
}
