import Foundation

/// How much longer than on a quiet Mac a test waits for something that takes wall time: 1
/// here, 4 on CI (where `CI` is set, as GitHub Actions sets it: a loaded virtual machine),
/// or `LOW_TEST_SLOWDOWN`. What a test checks stays the same; only how long it waits for it
/// grows.
enum Slowdown {
    static let factor: Double = {
        let env = ProcessInfo.processInfo.environment
        if let set = env["LOW_TEST_SLOWDOWN"].flatMap(Double.init), set >= 1 { return set }
        return env["CI"] == nil ? 1 : 4
    }()

    /// `seconds`, scaled.
    static func seconds(_ seconds: Double) -> Double { seconds * factor }

    /// `duration`, scaled.
    static func duration(_ duration: Duration) -> Duration { duration * factor }
}
