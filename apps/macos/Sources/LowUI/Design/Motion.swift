import SwiftUI

/// The three durations of ui-spec 3.8.
public enum MotionSpeed: Hashable, Sendable {
    /// 90 ms: colour changes on hover and press; the selected segment sliding.
    case fast
    /// 140 ms: a floating surface appearing; a disclosure opening.
    case base
    /// 220 ms: the side panes opening and closing; a toast entering.
    case slow

    /// The duration in seconds.
    public var seconds: Double {
        switch self {
        case .fast: Double(Tokens.Motion.fastMs) / 1000
        case .base: Double(Tokens.Motion.baseMs) / 1000
        case .slow: Double(Tokens.Motion.slowMs) / 1000
        }
    }
}

extension Look {
    /// Motion is reduced: by the setting, and always in low-memory mode (10.3). Every
    /// duration is then 0. The spinner stops turning only with the setting itself: in
    /// low-memory mode it turns 4 times a second, as 10.3's table says (3.8 rule 7 says it
    /// stops; the two disagree, and the lead decides).
    public var reducesMotion: Bool { reduceMotion || lowMemory }

    /// The animation for something appearing or growing (`easing.enter`), or nil when
    /// motion is reduced.
    public func animation(_ speed: MotionSpeed) -> Animation? {
        guard !reducesMotion else { return nil }
        let e = Tokens.Motion.Easing.enter
        return .timingCurve(e[0], e[1], e[2], e[3], duration: speed.seconds)
    }

    /// The animation for something leaving (`easing.exit`, which always takes `fast_ms`),
    /// or nil when motion is reduced.
    public var exitAnimation: Animation? {
        guard !reducesMotion else { return nil }
        let e = Tokens.Motion.Easing.exit
        return .timingCurve(e[0], e[1], e[2], e[3], duration: MotionSpeed.fast.seconds)
    }

    /// Steps of the spinner a second: 8, or 4 while a local model reads the prompt and in
    /// low-memory mode.
    public func spinnerFps(reading: Bool) -> Int {
        let normal = lowMemory ? Tokens.LowMemory.spinnerFps : Tokens.Motion.spinnerFps
        return reading ? min(normal, Tokens.Motion.spinnerFpsReading) : normal
    }

    /// Redraws of streamed text a second: 30, or 20 in low-memory mode.
    public var streamFps: Int {
        lowMemory ? Tokens.LowMemory.streamFps : Tokens.Motion.streamFps
    }
}
