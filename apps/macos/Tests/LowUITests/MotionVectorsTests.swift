import Foundation
import LowClient
import Testing

@testable import LowUI

/// The motion vectors (`tests/fixtures/ui/motion-vectors.json`, from `low_view::motion`):
/// the app's springs step along the same curve as the egui app's, and its tier follows the
/// same rule (ui-spec 3.8).
@Suite("Motion: the shared springs and the tier (3.8)")
struct MotionVectorsTests {
    struct Vectors: Decodable {
        struct Spring: Decodable {
            var response: Double
            var damping: Double
            var frames: Int
            var x: [Double]
        }

        var fps: Double
        var springs: [String: Spring]
    }

    private func vectors() throws -> Vectors {
        let url = Fixture.directory.deletingLastPathComponent()
            .appendingPathComponent("ui/motion-vectors.json")
        return try JSONDecoder().decode(Vectors.self, from: Data(contentsOf: url))
    }

    @Test("each spring steps from 0 to 100 as the vectors say, and settles on the same frame")
    func springs() throws {
        let v = try vectors()
        let named: [(String, MotionSpring)] = [
            ("snappy", .snappy), ("smooth", .smooth), ("gentle", .gentle),
        ]
        for (name, spring) in named {
            let want = try #require(v.springs[name])
            #expect(abs(spring.response - want.response) < 1e-6, "\(name)")
            #expect(abs(spring.dampingFraction - want.damping) < 1e-6, "\(name)")
            var s = SpringState(at: 0)
            var frames: [Double] = []
            while frames.count < 240 {
                let done = s.step(spring, to: 100, dt: 1 / v.fps)
                frames.append(s.x)
                if done { break }
            }
            #expect(frames.count == want.frames, "\(name)")
            for (got, expected) in zip(frames, want.x) {
                #expect(abs(got - expected) < 0.01, "\(name)")
            }
        }
    }

    @Test("the tier: the system and low-memory mode reduce; auto balances with a local model")
    func tier() {
        #expect(Look().motion == .full)
        #expect(Look(reduceMotion: true).motion == .reduced)
        #expect(Look(lowMemory: true).motion == .reduced)
        var local = Look()
        local.localModelLoaded = true
        #expect(local.motion == .balanced)
        local.motionSetting = .full
        #expect(local.motion == .full)
        #expect(Look().spring(.snappy) != nil && Look(reduceMotion: true).spring(.snappy) == nil)
        #expect(MotionTier.reduced.ambientFps == 4 && MotionTier.full.ambientFps == 30)
    }
}
