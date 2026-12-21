import SwiftUI

/// The durations of ui-spec 3.8.
public enum MotionSpeed: Hashable, Sendable {
    /// 90 ms: hover and press colour.
    case micro
    /// 140 ms: small fades, chevrons, exits.
    case fast
    /// 200 ms: a disclosure, a popover, the pill, a card.
    case base
    /// 320 ms: the side panes, sheets, a route change.
    case slow
    /// 420 ms: the longest transition allowed.
    case page

    /// The duration in seconds.
    public var seconds: Double {
        switch self {
        case .micro: Double(Tokens.Motion.microMs) / 1000
        case .fast: Double(Tokens.Motion.fastMs) / 1000
        case .base: Double(Tokens.Motion.baseMs) / 1000
        case .slow: Double(Tokens.Motion.slowMs) / 1000
        case .page: Double(Tokens.Motion.pageMs) / 1000
        }
    }
}

/// The springs of `[motion.spring]`: a response in seconds and a damping fraction, the two
/// numbers `.spring(response:dampingFraction:)` takes (`low_view::motion::Spring`).
public enum MotionSpring: Hashable, Sendable {
    /// Toggles, the segmented thumb, the pill, a press.
    case snappy
    /// Panes, the follow glide, progress values.
    case smooth
    /// The launch's dock, sheets.
    case gentle

    private var pair: [Double] {
        switch self {
        case .snappy: Tokens.Motion.Spring.snappy
        case .smooth: Tokens.Motion.Spring.smooth
        case .gentle: Tokens.Motion.Spring.gentle
        }
    }

    public var response: Double { pair[0] }
    public var dampingFraction: Double { pair[1] }
}

/// `[app] motion`: what the user chose (`low_view::motion::MotionSetting`).
public enum MotionSetting: String, Codable, Hashable, Sendable, CaseIterable {
    case auto
    case full
    case balanced
    case reduced
}

/// How much moves (ui-spec 3.8, `low_view::motion::Tier`): `full`; `balanced` while this
/// host has a local model loaded (the ambient indicator slows); `reduced`, where states
/// change at once and the indicator steps 4 times a second.
public enum MotionTier: String, Codable, Hashable, Sendable {
    case full
    case balanced
    case reduced

    /// The tier for a setting. The system's "Reduce motion" and low-memory mode always
    /// reduce; otherwise `auto` is balanced while a local model is loaded, else full.
    public static func choose(
        _ setting: MotionSetting, reduceMotion: Bool, lowMemory: Bool, localModelLoaded: Bool
    ) -> MotionTier {
        if reduceMotion || lowMemory { return .reduced }
        switch setting {
        case .auto: return localModelLoaded ? .balanced : .full
        case .full: return .full
        case .balanced: return .balanced
        case .reduced: return .reduced
        }
    }

    /// Whether anything is animated.
    public var transitions: Bool { self != .reduced }

    /// Frames a second of the ambient indicator where the app draws it (the stepped glyph
    /// of the reduced tier); the render server runs the `CALayer` one otherwise.
    public var ambientFps: Int {
        switch self {
        case .full: Tokens.Motion.ambientFps
        case .balanced: Tokens.Motion.ambientFpsBalanced
        case .reduced: Tokens.Motion.spinnerFpsReading
        }
    }
}

/// A spring's value and velocity, integrated as `low_view::motion::SpringState` does:
/// semi-implicit Euler in 4 ms steps, a frame clamped to 1/30 s, settled within `distance`
/// of the target and slower than `speed`, then snapped. SwiftUI animates with its own
/// `.spring`; this is for values the app drives itself, and it keeps both apps' motion on
/// the same curve (`tests/fixtures/ui/motion-vectors.json`).
public struct SpringState: Hashable, Sendable {
    public var x: Double
    public var v: Double

    public init(at x: Double) {
        self.x = x
        v = 0
    }

    /// Move towards `target` for `dt` seconds; true once it has arrived (and snapped).
    public mutating func step(
        _ spring: MotionSpring, to target: Double, dt: Double, distance: Double = 0.5,
        speed: Double = 5
    ) -> Bool {
        let omega = 2 * Double.pi / spring.response
        let k = omega * omega
        let c = 2 * spring.dampingFraction * omega
        var left = min(max(dt, 0), 1.0 / 30)
        while left > 0 {
            let h = min(left, 0.004)
            v += (-k * (x - target) - c * v) * h
            x += v * h
            left -= h
        }
        if abs(x - target) < distance && abs(v) < speed {
            x = target
            v = 0
            return true
        }
        return false
    }
}

extension Look {
    /// Motion is reduced: by the setting, the system's setting, and always in low-memory
    /// mode (10.3). Every duration is then 0 and the working indicator steps 4 times a
    /// second (3.8 and 10.3 agree since the frontier round).
    public var reducesMotion: Bool { motion == .reduced }

    /// What runs stands still (5.9): the user asked for reduced motion (the system's
    /// setting, `[app] reduce_motion`, `[app] motion = "reduced"`). Low-memory mode only
    /// slows it: running spinners step 4 times a second, the working indicator is the
    /// stepped glyph.
    public var marksStill: Bool { reduceMotion || motionSetting == .reduced }

    /// The animation for something appearing or growing (`easing.enter`), or nil when
    /// motion is reduced.
    public func animation(_ speed: MotionSpeed) -> Animation? {
        guard !reducesMotion else { return nil }
        let e = Tokens.Motion.Easing.enter
        return .timingCurve(e[0], e[1], e[2], e[3], duration: speed.seconds)
    }

    /// The animation for something moving between two resting places (`easing.in_out`),
    /// or nil when motion is reduced.
    public func moveAnimation(_ speed: MotionSpeed) -> Animation? {
        guard !reducesMotion else { return nil }
        let e = Tokens.Motion.Easing.inOut
        return .timingCurve(e[0], e[1], e[2], e[3], duration: speed.seconds)
    }

    /// The animation for something leaving (`easing.exit`, which always takes `fast_ms`),
    /// or nil when motion is reduced.
    public var exitAnimation: Animation? {
        guard !reducesMotion else { return nil }
        let e = Tokens.Motion.Easing.exit
        return .timingCurve(e[0], e[1], e[2], e[3], duration: MotionSpeed.fast.seconds)
    }

    /// A spring of `[motion.spring]`, or nil when motion is reduced.
    public func spring(_ spring: MotionSpring) -> Animation? {
        guard !reducesMotion else { return nil }
        return .spring(response: spring.response, dampingFraction: spring.dampingFraction)
    }

    /// Steps of the spinner a second: 8, or 4 while a local model reads the prompt and in
    /// low-memory mode.
    public func spinnerFps(reading: Bool) -> Int {
        let normal = lowMemory ? Tokens.LowMemory.spinnerFps : Tokens.Motion.spinnerFps
        return reading ? min(normal, Tokens.Motion.spinnerFpsReading) : normal
    }

    /// Text layouts of a streamed reply a second: 30, or 20 in low-memory mode.
    public var streamFps: Int {
        lowMemory ? Tokens.LowMemory.streamFps : Tokens.Motion.streamFps
    }
}

/// The system's "Reduce motion" setting as LOW's views fold it in (9.2): SwiftUI's own,
/// unless a view above pins it with `systemReduceMotionPin`. The app never pins it. The
/// tests that check the full tier do, because GitHub's macOS runners have the setting on
/// (their image turns it on), which would put every window there in the reduced tier.
@propertyWrapper
struct SystemReduceMotion: DynamicProperty {
    @Environment(\.accessibilityReduceMotion) private var system
    @Environment(\.systemReduceMotionPin) private var pin

    init() {}

    var wrappedValue: Bool { pin ?? system }
}

private struct SystemReduceMotionPinKey: EnvironmentKey {
    static let defaultValue: Bool? = nil
}

extension EnvironmentValues {
    /// Takes the place of the system's "Reduce motion" setting when set; for the tests.
    var systemReduceMotionPin: Bool? {
        get { self[SystemReduceMotionPinKey.self] }
        set { self[SystemReduceMotionPinKey.self] = newValue }
    }
}
