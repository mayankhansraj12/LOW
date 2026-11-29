import LowModels
import Testing

@Suite("The launch animation plays as [app] intro says")
struct LaunchIntroTests {
    @Test("always by default, once per minor version, never; not in low memory or a self-test")
    func due() {
        #expect(LaunchIntro.minorVersion("0.9.3") == "0.9")
        #expect(LaunchIntro.minorVersion("1.0.0-beta.1") == "1.0")
        #expect(LaunchIntro.minorVersion("2") == "2")
        func due(_ setting: String?, _ seen: String?, low: Bool = false, test: Bool = false)
            -> Bool
        {
            LaunchIntro.isDue(
                setting: setting, seen: seen, version: "0.9.3", lowMemory: low, selfTest: test)
        }
        #expect(due(nil, "0.9"))
        #expect(due("always", "0.9"))
        #expect(!due("never", nil))
        #expect(due("once", nil) && due("once", "0.8"))
        #expect(!due("once", "0.9"))
        #expect(!due(nil, nil, low: true))
        #expect(!due(nil, nil, test: true))
    }
}
