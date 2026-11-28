import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// Settings › Permissions › Sandbox on a FakeHost: the status, "Check again", the probes.
@MainActor
struct SandboxModelTests {
    static let verified = SandboxStatus(
        kind: .seatbelt, state: .verified, enabled: true, auto: true,
        detail: "macOS 27.2.1 · /usr/bin/sandbox-exec", checked: "2026-11-29 00:30",
        probes: [
            SandboxProbe(name: "write_outside_refused", ok: true),
            SandboxProbe(name: "network_refused", ok: true),
        ])

    static let failed = SandboxStatus(
        kind: .seatbelt, state: .failed, enabled: true,
        reason: "The check failed: network_refused.", remedy: "Commands are not run.",
        checked: "2026-11-29 00:31",
        probes: [SandboxProbe(name: "network_refused", ok: false, detail: "connected to 127.0.0.1")]
    )

    @Test("the status reads, Check again runs the probes, and another window's check lands")
    func checks() async throws {
        let host = FakeHost()
        host.reply(RPC.SandboxStatus.self, with: Self.verified)
        host.reply(RPC.SandboxCheck.self, with: Self.failed)
        let model = SandboxModel(client: host)
        #expect(SandboxModel.line(model.status) == "Not checked yet")
        await model.load()
        #expect(
            SandboxModel.line(model.status)
                == "Verified · macOS 27.2.1 · /usr/bin/sandbox-exec · checked 2026-11-29 00:30")
        #expect(
            SandboxModel.probeLines(model.status)
                == ["Passed · write_outside_refused", "Passed · network_refused"])
        #expect(model.buttonTitle == "Check again")
        await model.check()
        #expect(host.calls.map(\.method) == ["sandbox.status", "sandbox.check"])
        #expect(
            SandboxModel.line(model.status)
                == "The check failed · checked 2026-11-29 00:31. The check failed: "
                + "network_refused. Commands are not run")
        #expect(
            SandboxModel.probeLines(model.status)
                == ["Failed · network_refused (connected to 127.0.0.1)"])
        model.apply(Self.verified)
        #expect(model.status == Self.verified && !model.checking)
        #expect(SandboxModel.line(SandboxStatus(enabled: false)) == "Off")
    }

    @Test("a sandbox event reaching Settings updates the Permissions page's status")
    func eventReachesThePage() {
        let host = FakeHost()
        let settings = SettingsModel(client: host, env: .testing())
        let page = SandboxModel(settings: settings)
        settings.apply(.app(.sandbox(Self.failed)))
        #expect(page.status == Self.failed)
    }
}
