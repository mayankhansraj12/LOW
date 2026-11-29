import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The terminal-frame parity check of plan-frontier 4.1, the Mac's half: a scripted stream
/// and scroll input interleave on a reference screen; the bridge's way of sending it (a full
/// frame on open and on a resize, then only the rows that changed, the latest picture after
/// a stall) feeds `TerminalModel`; at every checkpoint the grid the model folded equals a
/// fresh full draw of the screen. `crates/low-bridge/tests/term.rs` checks the host's half.
@MainActor
@Suite("Terminal frames: row patches fold into the same grid as a full draw (4.1)")
struct TerminalParityTests {
    let sid: SessionID = "20261129-0000-parity"

    /// A seeded generator, so a failure replays (xorshift, as the Rust fuzz uses).
    struct Rng {
        var state: UInt64
        mutating func next() -> UInt64 {
            state ^= state << 13
            state ^= state >> 7
            state ^= state << 17
            return state
        }
        mutating func below(_ n: Int) -> Int { Int(next() % UInt64(max(1, n))) }
    }

    /// What the terminal shows: a transcript of lines, a window `top` lines from its start
    /// (or following its end), a header and a composer row.
    struct Screen {
        var cols = 48
        var rows = 14
        var transcript: [String] = []
        /// Lines above the bottom of the window; 0 follows the end.
        var scroll = 0
        var draft = ""

        var bodyRows: Int { rows - 2 }

        mutating func clampScroll() {
            scroll = min(max(scroll, 0), max(0, transcript.count - bodyRows))
        }

        /// Every row as the terminal draws it: blank rows have no runs.
        func draw() -> [TermLine] {
            var out: [TermLine] = []
            func row(_ y: Int, _ text: String) {
                let cut = String(text.prefix(cols))
                let trimmed = cut.replacingOccurrences(
                    of: "\\s+$", with: "", options: .regularExpression)
                out.append(TermLine(y: y, runs: trimmed.isEmpty ? [] : [TermRun(x: 0, trimmed)]))
            }
            row(0, " LOW  parity · \(transcript.count) lines")
            let end = max(0, transcript.count - scroll)
            let start = max(0, end - bodyRows)
            let shown = Array(transcript[start..<end])
            for i in 0..<bodyRows {
                row(1 + i, i < shown.count ? shown[i] : "")
            }
            row(rows - 1, "› " + draft)
            return out
        }
    }

    /// The bridge's sending side: a full frame, or the rows that differ from what it sent.
    struct Sender {
        var seq = 0
        var sent: [TermLine] = []
        var size = (cols: 0, rows: 0)

        mutating func frame(_ screen: Screen, sid: SessionID) -> TermFrame {
            seq += 1
            let now = screen.draw()
            defer {
                sent = now
                size = (screen.cols, screen.rows)
            }
            if size != (screen.cols, screen.rows) || sent.count != now.count {
                return TermFrame(
                    id: sid, seq: seq, cols: screen.cols, rows: screen.rows,
                    cursor: TermCursor(x: 2 + screen.draft.count, y: screen.rows - 1), full: true,
                    lines: now)
            }
            let changed = zip(sent, now).filter { $0 != $1 }.map(\.1)
            return TermFrame(
                id: sid, seq: seq, cols: screen.cols, rows: screen.rows,
                cursor: TermCursor(x: 2 + screen.draft.count, y: screen.rows - 1), full: false,
                lines: changed)
        }
    }

    /// The grid a fresh full frame of `screen` gives.
    func fresh(_ screen: Screen) -> String {
        let term = TerminalModel(session: sid, client: FakeHost(), env: .testing())
        var s = Sender()
        term.apply(s.frame(screen, sid: sid))
        return term.text
    }

    @Test("2,000 seeded steps of streaming, scrolling, typing, stalls, stale frames and resizes")
    func seeded() {
        for seed: UInt64 in [0x9E37_79B9_7F4A_7C15, 42, 7_777] {
            var rng = Rng(state: seed)
            var screen = Screen()
            var sender = Sender()
            let term = TerminalModel(session: sid, client: FakeHost(), env: .testing())
            term.apply(sender.frame(screen, sid: sid))
            var stalled = false
            var lastFrame: TermFrame?
            for step in 0..<2_000 {
                switch rng.below(12) {
                case 0...3:
                    // The stream: a new line, or the last one grows.
                    if screen.transcript.isEmpty || rng.below(3) == 0 {
                        screen.transcript.append("line \(screen.transcript.count) ")
                    } else {
                        let words = ["token", "漢字", "ok", "→", "cargo test", "x"]
                        screen.transcript[screen.transcript.count - 1] +=
                            words[rng.below(words.count)] + " "
                    }
                    // Lines arriving while scrolled up do not move the window (C2).
                    if screen.scroll > 0 { screen.scroll += 1 }
                case 4...5:
                    // The wheel: three lines a notch, either way.
                    screen.scroll += rng.below(2) == 0 ? 3 : -3
                case 6:
                    screen.scroll = rng.below(2) == 0 ? 0 : screen.transcript.count
                case 7...8:
                    if rng.below(4) == 0 {
                        screen.draft = ""
                    } else {
                        screen.draft += String("abcdef".randomElement(using: &rng) ?? "a")
                    }
                case 9:
                    // A stall: frames are not sent, then the latest picture is.
                    stalled.toggle()
                case 10:
                    // A stale frame arrives late: it is dropped.
                    if let old = lastFrame, !old.full { term.apply(old) }
                default:
                    if rng.below(10) == 0 {
                        screen.cols = 30 + rng.below(40)
                        screen.rows = 8 + rng.below(12)
                    }
                }
                screen.clampScroll()
                if !stalled {
                    let frame = sender.frame(screen, sid: sid)
                    term.apply(frame)
                    lastFrame = frame
                }
                if step % 25 == 24 || step == 1_999 {
                    if stalled {
                        stalled = false
                        term.apply(sender.frame(screen, sid: sid))
                    }
                    #expect(
                        term.text == fresh(screen), "seed \(seed) step \(step)")
                    #expect(term.rows == screen.rows && term.cols == screen.cols)
                }
            }
        }
    }

    @Test("a row that goes blank is removed, not kept from before")
    func blankRows() {
        var screen = Screen(cols: 20, rows: 4)
        screen.transcript = ["one", "two"]
        var sender = Sender()
        let term = TerminalModel(session: sid, client: FakeHost(), env: .testing())
        term.apply(sender.frame(screen, sid: sid))
        screen.transcript = []
        term.apply(sender.frame(screen, sid: sid))
        #expect(term.text == fresh(screen))
        #expect(term.lines[1] == nil && term.lines[2] == nil)
    }
}

extension TerminalParityTests.Rng: RandomNumberGenerator {}
