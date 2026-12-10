import AppKit
import Foundation
import LowClient
import LowModels
import LowProtocol
import LowUI
import SwiftUI

// `LowApp --hero-frames DIR [--light]`: the frames of the README's animated picture
// (`scripts/hero-gif.sh` turns them into `docs/assets/hero-mac-{dark,light}.gif`).
//
// The window is the hero shot's (`Screens`: the agents screen, 1280 by 860, sidebar open,
// inspector on Agents), on FakeHost replaying `tests/fixtures/ui/screens/agents.jsonl` cut
// back to before turn 6. The picture opens with the launch animation (`LaunchStill`, drawn
// over the window at each frame's moment, as the overlay plays it in the app); then the
// message of turn 6 is typed into the composer and sent, the answer streams in, its four
// sub-agents start and move on, and one stops for approval: the hero shot, held, then
// faded back to the launch's field so the picture loops.
//
// Frames are written as `DIR/frame-00000.png` and on, at the screen's scale (2x on
// Retina), `HeroFrames.fps` per second of the picture. Nothing is read from or written to
// the user's settings, and nothing outside DIR.

@MainActor
enum HeroFrames {
    /// Frames per second of the picture.
    static let fps = 20.0
    /// The window, as the hero shot's.
    static let size = CGSize(width: 1280, height: 860)
    /// The session on screen.
    static let session = SessionID("20261127-0915-k3f9aq")
    /// Turn 6's message, typed into the composer.
    static let message =
        "The parser test tokens_after_comment fails about one run in five. Find out why and fix it."
    /// The answer, streamed a word at a time.
    static let answer = "I'll look at four things at once."

    /// The picture's moments, in seconds.
    enum At {
        /// The launch's field alone before its first frame.
        static let preroll = 0.25
        static var launch: Double { preroll }
        static var typing: Double { preroll + LaunchStillClock.length + 0.55 }
        static let typeSeconds = 2.4
        static var send: Double { typing + typeSeconds + 0.45 }
        static var answer: Double { send + 0.55 }
        static let answerSeconds = 0.6
        static var agents: Double { answer + answerSeconds + 0.35 }
        static var steps: Double { agents + 1.1 }
        static var approval: Double { steps + 0.9 }
        static var fade: Double { approval + 3.2 }
        static let fadeSeconds = 0.45
        static var end: Double { fade + fadeSeconds }
    }

    /// Write the frames into `dir`; the exit code.
    static func run(into dir: URL, light: Bool) async -> Int32 {
        do {
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let count = try await frames(into: dir, theme: light ? "low-light" : "low-dark")
            print("wrote \(count) frames, \(fps) per second, into \(dir.path)")
            return 0
        } catch {
            FileHandle.standardError.write(Data("LowApp: hero frames: \(error)\n".utf8))
            return 1
        }
    }

    /// The app's clock, moved by the picture: sub-agents' times count up as they work.
    final class Clock: WallClock, @unchecked Sendable {
        var date: Date
        init(_ date: Date) { self.date = date }
        func now() -> Date { date }
    }

    static func frames(into dir: URL, theme: String) async throws -> Int {
        let (start, final) = try fixtures()
        // Turn 6's sub-agents start 42 s before `now`; the picture shows those 44 s in the
        // time from the send to the approval.
        let clock = Clock(Screens.now.addingTimeInterval(-44))
        let app = try await Screens.screen(start, theme: theme, clock: clock)
        let host = try Screens.require(app.client as? FakeHost, "the fake host")
        let model = try Screens.require(app.sessions.model(for: session), "the session's model")
        app.window.setSidebar(true)
        app.openInspector(on: .agents, for: session)
        app.windowResized(to: Double(size.width))
        await host.settle()

        let stage = LaunchStage()
        let still = LaunchStillClock(stage: stage)
        still.time = -At.preroll
        let view = RootView(model: app)
            .environment(stage)
            .overlay {
                LaunchStill(clock: still, look: app.look)
                    .ignoresSafeArea()
                    .allowsHitTesting(false)
            }
        let window = Screens.makeWindow(AnyView(view), size: size, chrome: true)
        defer { window.close() }
        for _ in 0..<40 {
            window.contentView?.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(25))
        }
        Screens.paintBand(Screens.band(theme), in: window)
        guard let frame = window.contentView?.superview ?? window.contentView else {
            throw Screens.Missing(description: "no window to draw")
        }

        var seq = final.seq
        func update(_ change: (inout SessionUpdate) -> Void) {
            seq += 1
            var u = SessionUpdate(id: session, seq: seq)
            change(&u)
            host.emit(.session(u))
        }
        func status(_ busy: Bool, _ phase: Phase, since: Date) -> Status {
            var s = final.status
            s.busy = busy
            s.phase = phase
            s.phaseSinceMs = Int(since.timeIntervalSince1970 * 1000)
            return s
        }
        func agent(_ call: String, _ change: (inout AgentView) -> Void = { _ in }) -> AgentView? {
            guard var a = final.agents?.first(where: { $0.call == call }) else { return nil }
            change(&a)
            return a
        }
        let cells = Dictionary(uniqueKeysWithValues: final.cells.map { ($0.index, $0) })

        // The script: what happens at each moment of the picture.
        var beats: [(at: Double, act: @MainActor () async -> Void)] = []
        // The message, typed.
        let letters = Array(message)
        for k in 1...letters.count {
            let at = At.typing + At.typeSeconds * Double(k) / Double(letters.count)
            beats.append(
                (
                    at,
                    {
                        // As typed, and pushed to the text view (which `edited` alone, the
                        // text view's own report, is not).
                        model.composer.edited("", caret: 0)
                        model.composer.fillIfEmpty(String(letters[..<k]))
                    }
                ))
        }
        // Sent: the box clears, the message joins the conversation, the model thinks.
        beats.append(
            (
                At.send,
                {
                    host.reply(RPC.SessionSend.self, with: SendResult(action: .sent))
                    model.composer.submit()
                    await model.composer.settle()
                    let now = clock.date
                    update {
                        if let user = cells[5] { $0.cells = [.put(user)] }
                        $0.status = status(true, .thinking, since: now)
                    }
                    host.emit(.app(.status(id: session, status: .running)))
                }
            ))
        // The answer streams in a word at a time.
        if var said = cells[6] {
            let words = answer.split(separator: " ", omittingEmptySubsequences: false)
            for k in 1...words.count {
                let at = At.answer + At.answerSeconds * Double(k - 1) / Double(words.count)
                let text = words[..<k].joined(separator: " ")
                beats.append(
                    (
                        at,
                        {
                            said.blocks = [Block(.paragraph, [Span(text)])]
                            said.textLen = text.count
                            said.streaming = k < words.count
                            let cell = said
                            let now = clock.date
                            update {
                                $0.cells = [.put(cell)]
                                if k == 1 { $0.status = status(true, .writing, since: now) }
                            }
                        }
                    ))
            }
        }
        // The four sub-agents start, one after another, the last one queued.
        let calls = ["toolu_01", "toolu_02", "toolu_03", "toolu_04"]
        let first = [
            "toolu_01": "glob src/**/*.rs", "toolu_02": "glob tests/**/*.rs",
            "toolu_03": "read docs/parser.md",
        ]
        for (k, call) in calls.enumerated() {
            beats.append(
                (
                    At.agents + 0.18 * Double(k),
                    {
                        let now = clock.date
                        update {
                            if let cell = cells[7 + k] { $0.cells = [.put(cell)] }
                            let node = agent(call) {
                                if call == "toolu_04" { return }
                                $0.status = .running
                                $0.phase = .tool
                                $0.step = first[call]
                                $0.steps = 1
                                $0.actions = 1
                                $0.tokensIn = 2400
                                $0.tokensOut = 0
                                $0.costUsd = nil
                                $0.pending = []
                                $0.startedMs = Int(now.timeIntervalSince1970 * 1000)
                            }
                            $0.agents = node.map { [$0] }
                            if k == 0 { $0.status = status(true, .tool, since: now) }
                        }
                        let live = min(k + 1, 3)
                        host.emit(.app(.status(id: session, status: .running, agents: live)))
                    }
                ))
        }
        // They move on: a search, a read, the docs being thought about.
        beats.append(
            (
                At.steps,
                {
                    update {
                        $0.agents = [
                            agent("toolu_01") { $0.status = .running },
                            agent("toolu_02") {
                                $0.status = .running
                                $0.phase = .tool
                                $0.step = "read tests/lexer.rs:1-150"
                                $0.steps = 2
                                $0.actions = 2
                                $0.tokensIn = 9800
                                $0.pending = []
                            },
                            agent("toolu_03") {
                                $0.phase = .tool
                                $0.step = "read docs/parser.md"
                                $0.tokensIn = 6100
                            },
                        ].compactMap { $0 }
                    }
                }
            ))
        // One asks to run the lexer's tests: the hero shot.
        beats.append(
            (
                At.approval,
                {
                    let now = clock.date
                    update {
                        $0.agents = calls.compactMap { agent($0) }
                        $0.pending = final.pending
                        $0.status = status(true, .waiting, since: now)
                    }
                    host.emit(
                        .app(
                            .status(
                                id: session, status: .needsApproval,
                                detail: "bash cargo test lexer")))
                    await host.settle()
                    let key = AgentTreeRows.agentKey("toolu_02")
                    model.agents.select(key)
                    model.agents.setOpen(key, true)
                    await model.agents.settle()
                }
            ))
        beats.sort { $0.at < $1.at }

        // The frames.
        let total = Int((At.end * fps).rounded())
        var next = 0
        for n in 0..<total {
            let t = Double(n) / fps
            // The launch's moment, then none; at the end, its field comes back.
            still.time = t < At.launch + LaunchStillClock.length ? t - At.launch : nil
            still.veil = t >= At.fade ? min(1, (t - At.fade) / At.fadeSeconds) : 0
            // The app's time: still until the send, then quick until the approval.
            let run = min(max((t - At.send) / (At.approval - At.send), 0), 1)
            clock.date = Screens.now.addingTimeInterval(-44 * (1 - run))
            var acted = false
            while next < beats.count, beats[next].at <= t {
                await beats[next].act()
                next += 1
                acted = true
            }
            if acted { await host.settle() }
            for _ in 0..<(acted ? 4 : 2) {
                window.contentView?.layoutSubtreeIfNeeded()
                try await Task.sleep(for: .milliseconds(15))
            }
            guard let rep = frame.bitmapImageRepForCachingDisplay(in: frame.bounds) else {
                throw Screens.Missing(description: "nothing drawn")
            }
            frame.cacheDisplay(in: frame.bounds, to: rep)
            let name = String(format: "frame-%05d.png", n)
            try Screens.png(rep).write(to: dir.appendingPathComponent(name))
        }
        return total
    }

    // MARK: The fixture

    /// The agents screen's fixture cut back to before turn 6 (its session idle, no turn 6
    /// cells, sub-agents or approval), and the whole session as the hero shot has it.
    static func fixtures() throws -> (start: Fixture, final: SessionState) {
        let url = Screens.ui.appendingPathComponent("screens/agents.jsonl")
        let whole = try Fixture(contentsOf: url)
        let attach = try Screens.require(
            whole.lines.first { $0.isReply && $0.id == attachReply(in: whole) },
            "the session.attach reply")
        let final = try attach.decode(Reply<SessionState>.self).result
        var lines: [String] = []
        for line in whole.lines {
            guard line.isReply, line.id == 3 || line.id == attach.id,
                var json = try JSONSerialization.jsonObject(with: line.raw) as? [String: Any],
                var msg = json["msg"] as? [String: Any],
                var result = msg["result"] as? [String: Any]
            else {
                lines.append(String(decoding: line.raw, as: UTF8.self))
                continue
            }
            if line.id == attach.id {
                let cells = (result["cells"] as? [[String: Any]]) ?? []
                let kept = cells.filter { ($0["index"] as? Int ?? 0) < 5 }
                result["cells"] = kept
                result["total_cells"] = kept.count
                result["agents"] = ((result["agents"] as? [[String: Any]]) ?? []).filter {
                    ($0["turn"] as? Int ?? 0) != 6
                }
                result["pending"] = [Any]()
                if var status = result["status"] as? [String: Any] {
                    status["busy"] = false
                    status["phase"] = "idle"
                    result["status"] = status
                }
            } else if var sessions = result["sessions"] as? [[String: Any]] {
                for i in sessions.indices where sessions[i]["id"] as? String == session.rawValue {
                    sessions[i]["status"] = "idle"
                    sessions[i]["detail"] = nil
                }
                result["sessions"] = sessions
            }
            msg["result"] = result
            json["msg"] = msg
            let data = try JSONSerialization.data(withJSONObject: json)
            lines.append(String(decoding: data, as: UTF8.self))
        }
        let start = try Fixture(name: "hero", jsonl: lines.joined(separator: "\n") + "\n")
        return (start, final)
    }

    /// The id of the request `session.attach`.
    static func attachReply(in fixture: Fixture) -> Int? {
        fixture.lines.first { $0.method == "session.attach" }?.id
    }

    struct Reply<T: Decodable>: Decodable {
        var result: T
    }
}
