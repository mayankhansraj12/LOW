import Foundation
import Observation
import SwiftUI

/// The spinner of something that runs (5.9, 3.8): a running tool's row, a running
/// sub-agent's line, a button or a card at work. The `spinner` glyph steps 45 degrees
/// `spinner_fps` (8) times a second, as the reduced tier's working indicator does at 4. One
/// clock turns every spinner on screen, together, and only the glyph is drawn again: the
/// rows around it are not laid out. In the reduced tier (the system's Reduce motion,
/// `[app] reduce_motion`, `[app] motion = "reduced"`, low-memory mode) it is the still
/// glyph. It takes the colour of the text it sits with.
public struct TurningSpinner: View {
    let size: GlyphSize
    @Environment(\.look) private var look

    public init(_ size: GlyphSize = .regular) {
        self.size = size
    }

    /// Whether spinners turn in a look: not in the reduced tier.
    public static func turns(_ look: Look) -> Bool {
        !look.reducesMotion
    }

    public var body: some View {
        if TurningSpinner.turns(look) {
            Turning(size: size)
        } else {
            LowGlyph(.spinner, size: size)
        }
    }

    /// The glyph at the clock's angle, on the clock while it is on screen.
    private struct Turning: View {
        let size: GlyphSize

        var body: some View {
            LowGlyph(.spinner, size: size)
                .rotationEffect(.degrees(SpinnerClock.shared.angle))
                .onAppear { SpinnerClock.shared.join() }
                .onDisappear { SpinnerClock.shared.leave() }
        }
    }
}

/// The one clock of the turning spinners: a step `spinner_fps` times a second while at
/// least one spinner is on screen, none otherwise. Steps count from a fixed moment, so the
/// spinners and the reduced tier's working indicator (`Spinner.angle`) stay in phase.
@MainActor @Observable final class SpinnerClock {
    static let shared = SpinnerClock()

    /// Steps since the reference date.
    private(set) var step = 0
    @ObservationIgnored private(set) var users = 0
    @ObservationIgnored private var timer: Timer?

    /// Seconds between steps: 1 / `spinner_fps`.
    static let interval = 1 / Double(Tokens.Motion.spinnerFps)

    /// The rotation in degrees: a whole number of 45-degree steps.
    var angle: Double { Double(step % 8) * 45 }

    /// Whether it steps (for the tests).
    var isTicking: Bool { timer != nil }

    func join() {
        users += 1
        guard timer == nil else { return }
        tick()
        let timer = Timer(timeInterval: SpinnerClock.interval, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.tick() }
        }
        // `.common`: it keeps turning while the transcript scrolls.
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    func leave() {
        users = max(0, users - 1)
        guard users == 0 else { return }
        timer?.invalidate()
        timer = nil
    }

    private func tick() {
        let now = Date().timeIntervalSinceReferenceDate / SpinnerClock.interval
        let step = Int(now.rounded(.down))
        if step != self.step { self.step = step }
    }
}
