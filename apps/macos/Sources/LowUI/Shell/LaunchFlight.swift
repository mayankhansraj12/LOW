import Foundation

/// The flights of the launch's dots (ui-spec 6.14), as `low_view::motion::intro` computes
/// them for the terminal and the egui app: the mark's lit dots leave the four corners and
/// spiral clockwise into place, inner dots first. Pure; positions are in dot space (one dot
/// is one unit). `tests/fixtures/ui/intro-vectors.json` pins eight dots at six moments,
/// which this port matches within 0.001. In `Float`, as the Rust is.
public struct LaunchFlight: Sendable {
    /// The seed of every launch: the same spiral each time.
    public static let seed: UInt64 = 0x4c4f_5721
    /// How far a dot's start is jittered from its corner, in dots.
    static let jitter: Float = 3
    /// The share of the assemble time over which the dots' starts are spread by rank.
    static let stagger: Float = 0.45
    /// The share of the assemble time one dot travels.
    static let travel: Float = 0.55

    /// One dot's flight.
    public struct Dot: Hashable, Sendable {
        public var target: SIMD2<Float>
        public var start: SIMD2<Float>
        public var r0: Float
        public var a0: Float
        public var r1: Float
        public var a1: Float
        /// The clockwise angle it travels: one whole turn plus the short way.
        public var sweep: Float
        public var u: Float
        /// Its place in landing order, inner first.
        public var rank: Int
    }

    public let centre: SIMD2<Float>
    /// The assemble phase, in seconds.
    public let assemble: Float
    public private(set) var dots: [Dot]

    /// The flights of dots landing on `targets` about `centre`, each leaving corner
    /// `i mod 4` of `corners` (top-left, top-right, bottom-right, bottom-left). The stream
    /// gives, per dot in order: `u`, then the x and y jitter.
    public init(
        targets: [SIMD2<Float>], centre: SIMD2<Float>, corners: [SIMD2<Float>],
        assemble: Float, seed: UInt64 = LaunchFlight.seed
    ) {
        self.centre = centre
        self.assemble = assemble
        var rng = XorShift(state: max(seed, 1))
        func polar(_ p: SIMD2<Float>) -> (Float, Float) {
            let d = p - centre
            return (hypotf(d.x, d.y), atan2f(d.y, d.x))
        }
        var dots: [Dot] = targets.enumerated().map { i, t in
            let u = rng.unit()
            let jx = (rng.unit() * 2 - 1) * LaunchFlight.jitter
            let jy = (rng.unit() * 2 - 1) * LaunchFlight.jitter
            let start = corners[i % 4] + SIMD2(jx, jy)
            let (r0, a0) = polar(start)
            let (r1, a1) = polar(t)
            return Dot(
                target: t, start: start, r0: r0, a0: a0, r1: r1, a1: a1,
                sweep: LaunchFlight.normalise(a1 - a0) + 2 * .pi, u: u, rank: 0)
        }
        let order = dots.indices.sorted { a, b in
            dots[a].r1 != dots[b].r1 ? dots[a].r1 < dots[b].r1 : a < b
        }
        for (rank, i) in order.enumerated() { dots[i].rank = rank }
        self.dots = dots
    }

    /// Into (-π, π].
    static func normalise(_ a: Float) -> Float {
        var a = a.truncatingRemainder(dividingBy: 2 * .pi)
        if a <= -.pi {
            a += 2 * .pi
        } else if a > .pi {
            a -= 2 * .pi
        }
        return a
    }

    /// When dot `i` leaves its corner, in seconds.
    public func delay(_ i: Int) -> Float {
        let n = Float(max(dots.count, 1))
        return LaunchFlight.stagger * assemble * Float(dots[i].rank) / n
    }

    /// How long one dot travels, in seconds.
    public var travelTime: Float { LaunchFlight.travel * assemble }

    /// Dot `i`'s own progress at `t` seconds.
    public func tau(_ i: Int, _ t: Float) -> Float {
        min(max((t - delay(i)) / travelTime, 0), 1)
    }

    /// Dot `i` at progress `tau`.
    public func position(_ i: Int, tau: Float) -> SIMD2<Float> {
        let d = dots[i]
        if tau >= 1 { return d.target }
        let r = d.r0 + (d.r1 - d.r0) * LaunchFlight.easeOutExpo(tau)
        let a = d.a1 - d.sweep * (1 - LaunchFlight.easeOutCubic(tau))
        return centre + SIMD2(r * cosf(a), r * sinf(a))
    }

    /// Dot `i` at `t` seconds.
    public func position(_ i: Int, at t: Float) -> SIMD2<Float> {
        position(i, tau: tau(i, t))
    }

    /// Every dot has landed.
    public func done(_ t: Float) -> Bool { t >= assemble }

    static func easeOutCubic(_ t: Float) -> Float {
        let t = min(max(t, 0), 1)
        return 1 - (1 - t) * (1 - t) * (1 - t)
    }

    /// `1 - 2^(-10 t)`, exactly 1 at 1.
    static func easeOutExpo(_ t: Float) -> Float {
        let t = min(max(t, 0), 1)
        return t >= 1 ? 1 : 1 - powf(2, -10 * t)
    }

    /// The lit dots (`#`) of a dot map, row by row, centred on `centre` in dot space.
    public static func targets(_ map: [String], centre: SIMD2<Float>) -> [SIMD2<Float>] {
        let rows = Float(map.count)
        let cols = Float(map.first?.count ?? 0)
        var out: [SIMD2<Float>] = []
        for (r, line) in map.enumerated() {
            for (c, ch) in line.enumerated() where ch == "#" {
                out.append(
                    centre + SIMD2(Float(c) + 0.5 - cols / 2, Float(r) + 0.5 - rows / 2))
            }
        }
        return out
    }
}

/// A deterministic xorshift64 stream: `unit` gives values in `[0, 1)`.
struct XorShift: Sendable {
    var state: UInt64

    mutating func unit() -> Float {
        var x = state
        x ^= x << 13
        x ^= x >> 7
        x ^= x << 17
        state = x
        return Float(Double(x >> 11) / Double(UInt64(1) << 53))
    }
}
