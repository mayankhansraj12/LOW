import Foundation
import LowClient
import Testing

@testable import LowUI

/// The launch animation (ui-spec 6.14): its dots fly as `low_view::motion::intro` says
/// (`tests/fixtures/ui/intro-vectors.json`), and the overlay's timeline ends.
@Suite("The launch animation")
struct LaunchTests {
    static func vectors() throws -> [String: Any] {
        let url = Fixture.directory.deletingLastPathComponent()
            .appendingPathComponent("ui/intro-vectors.json")
        let json = try JSONSerialization.jsonObject(with: Data(contentsOf: url))
        return try #require(json as? [String: Any])
    }

    static func float(_ v: Any?) -> Float { (v as? NSNumber)?.floatValue ?? .nan }

    static func point(_ v: Any?) -> SIMD2<Float> {
        let a = v as? [Any] ?? []
        return SIMD2(float(a.first), float(a.last))
    }

    @Test("the dots of intro-vectors.json fly where low_view says, within 0.001")
    func vectors() throws {
        let v = try Self.vectors()
        #expect(v["map"] as? String == "1x")
        let centre = Self.point(v["centre"])
        let corners = try #require(v["corners"] as? [Any]).map(Self.point)
        let seed = try #require((v["seed"] as? NSNumber)?.uint64Value)
        #expect(seed == LaunchFlight.seed)
        let targets = LaunchFlight.targets(Brand.dots1x, centre: centre)
        #expect(targets.count == (v["count"] as? Int))
        let flight = LaunchFlight(
            targets: targets, centre: centre, corners: corners, assemble: Self.float(v["assemble"]),
            seed: seed)
        let dots = try #require(v["dots"] as? [[String: Any]])
        #expect(dots.count == 8)
        func near(_ a: SIMD2<Float>, _ b: SIMD2<Float>) -> Bool {
            abs(a.x - b.x) < 0.001 && abs(a.y - b.y) < 0.001
        }
        for dot in dots {
            let i = try #require(dot["dot"] as? Int)
            #expect(flight.dots[i].rank == dot["rank"] as? Int, "dot \(i)")
            #expect(near(flight.dots[i].start, Self.point(dot["start"])), "dot \(i)")
            #expect(near(flight.dots[i].target, Self.point(dot["target"])), "dot \(i)")
            for at in try #require(dot["at"] as? [[String: Any]]) {
                let t = Self.float(at["t"])
                let want = SIMD2(Self.float(at["x"]), Self.float(at["y"]))
                let have = flight.position(i, at: t)
                #expect(near(have, want), "dot \(i) at \(t): \(have) for \(want)")
                #expect(abs(flight.tau(i, t) - Self.float(at["tau"])) < 0.001)
            }
        }
        #expect(flight.done(Self.float(v["assemble"])))
    }

    @Test("the apps' map: 910 dots, all landed by the end of the assemble phase")
    func apps() {
        let flight = LaunchTimeline.flight(field: CGSize(width: 1440, height: 932))
        #expect(flight.dots.count == 910)
        let t = Float(LaunchTimeline.assemble)
        for i in flight.dots.indices {
            #expect(flight.delay(i) + flight.travelTime <= t + 1e-4)
            #expect(flight.position(i, at: t) == flight.dots[i].target)
        }
    }
}
