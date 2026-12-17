import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// What a session says of its own sandbox (`Status.sandbox`, `Cell.outside_sandbox`), as
/// `low_view::sandbox` says it: the chip and its tooltip, the Allow everything line, the
/// mark on a command that ran outside it, and Settings' state word.
@MainActor
@Suite("Each session's own sandbox")
struct SessionSandboxTests {
    typealias Kit = DockTestKit
    typealias W = SessionSandboxWords

    private func on(_ net: NetMode) -> SessionSandbox {
        SessionSandbox(state: .verified, kind: .seatbelt, net: net)
    }

    @Test("the words are low_view's (words.json)")
    func words() throws {
        let words = try #require(
            try AgentsWordsTests.ui("words.json")["words"] as? [String: String])
        let ours: [String: String] = [
            "SANDBOX_CHIP_ON": W.chipOn, "SANDBOX_CHIP_ON_NETWORK": W.chipOnNetwork,
            "SANDBOX_CHIP_ON_ALLOWLIST": W.chipOnAllowlist,
            "SANDBOX_CHIP_CHECKING": W.chipChecking, "SANDBOX_CHIP_OFF": W.chipOff,
            "SANDBOX_CHIP_UNAVAILABLE": W.chipUnavailable, "SANDBOX_CHIP_FAILED": W.chipFailed,
            "SANDBOX_TIP_ON": W.tipOn, "SANDBOX_TIP_NET_OFF": W.tipNetOff,
            "SANDBOX_TIP_NET_ON": W.tipNetOn, "SANDBOX_TIP_NET_ALLOWLIST": W.tipNetAllowlist,
            "SANDBOX_TIP_CHECKING": W.tipChecking, "SANDBOX_TIP_OFF": W.tipOff,
            "SANDBOX_TIP_UNAVAILABLE": W.tipUnavailable, "SANDBOX_TIP_FAILED": W.tipFailed,
            "SANDBOX_TIP_LEAVE": W.tipLeave, "SANDBOX_TIP_LEAVE_ASKS": W.tipLeaveAsks,
            "SANDBOX_TIP_NEW_SESSIONS": W.tipNewSessions,
            "ALLOW_ALL_SANDBOX_ON": W.allowAllOn, "ALLOW_ALL_NET_OFF": W.allowAllNetOff,
            "ALLOW_ALL_NET_ALLOWLIST": W.allowAllNetAllowlist, "ALLOW_ALL_LEAVE": W.allowAllLeave,
            "ALLOW_ALL_LEAVE_ASKS": W.allowAllLeaveAsks,
            "ALLOW_ALL_SANDBOX_CHECKING": W.allowAllChecking,
            "ALLOW_ALL_SANDBOX_OFF": W.allowAllOff,
            "ALLOW_ALL_SANDBOX_UNAVAILABLE": W.allowAllUnavailable,
            "ALLOW_ALL_SANDBOX_FAILED": W.allowAllFailed, "OUTSIDE_SANDBOX": W.outside,
            "SANDBOX_SWITCH_UNAVAILABLE": SandboxModel.line(
                SandboxStatus(state: .unavailable, enabled: true)),
            "SANDBOX_UNAVAILABLE": SandboxModel.line(SandboxStatus(state: .unavailable)),
        ]
        for (name, text) in ours {
            #expect(words[name] == text, "\(name)")
        }
    }

    @Test("Status.sandbox and Cell.outside_sandbox decode, and are left out when absent")
    func wire() throws {
        let own = try Wire.decode(
            SessionSandbox.self,
            from: Data(
                (#"{"state":"unavailable","kind":"none","net":"off","#
                    + #""reason":"LOW_SANDBOX_MECHANISM is set to none","#
                    + #""always_ask_to_leave":true}"#).utf8))
        #expect(
            own
                == SessionSandbox(
                    state: .unavailable, kind: .none, net: .off,
                    reason: "LOW_SANDBOX_MECHANISM is set to none", alwaysAskToLeave: true))
        let status = try Wire.decode(
            Status.self, from: Wire.encode(Status(model: "m", sandbox: own)))
        #expect(status.sandbox == own)
        var older = status
        older.sandbox = nil
        let back = try Wire.decode(Status.self, from: Wire.encode(older))
        #expect(back.sandbox == nil)
        #expect(!String(decoding: try Wire.encode(older), as: UTF8.self).contains("sandbox"))
        // Only `state` is required.
        let bare = try Wire.decode(SessionSandbox.self, from: Data(#"{"state":"checking"}"#.utf8))
        #expect(bare == SessionSandbox(state: .checking))
        #expect(bare.on)

        let cell = Cell(index: 0, version: 1, kind: .tool, title: "bash npm i")
        let plain = String(decoding: try Wire.encode(cell), as: UTF8.self)
        #expect(!plain.contains("outside_sandbox"))
        #expect(try !Wire.decode(Cell.self, from: Data(plain.utf8)).outsideSandbox)
        var outside = cell
        outside.outsideSandbox = true
        let marked = try Wire.decode(Cell.self, from: Wire.encode(outside))
        #expect(marked.outsideSandbox)
    }

    @Test("the chip says the session's own state, the warning colour only when it fails")
    func chip() {
        let c = { (s: SessionSandbox) in W.chip(s).map { [$0.text, "\($0.warn)"] } }
        #expect(c(on(.off)) == ["sandbox on", "false"])
        #expect(c(on(.on)) == ["sandbox on · network", "false"])
        #expect(c(on(.allowlist)) == ["sandbox on · allowlist", "false"])
        #expect(c(SessionSandbox()) == ["sandbox off", "false"])
        #expect(c(SessionSandbox(state: .checking)) == ["sandbox checking", "false"])
        #expect(c(SessionSandbox(state: .unavailable)) == ["sandbox unavailable", "true"])
        #expect(c(SessionSandbox(state: .failed)) == ["sandbox check failed", "true"])
    }

    @Test("the tooltip says what happens, what leaving does, and when Settings changed")
    func tip() {
        let s = on(.off)
        #expect(
            W.tip(s, mode: .ask, now: nil)
                == "Commands start inside the OS sandbox: they write only in the project and the "
                + "temporary folders, and cannot use the network.")
        #expect(W.tip(on(.on), mode: .ask, now: nil).hasSuffix("and may use the network."))
        #expect(
            W.tip(s, mode: .allowAll, now: nil)
                .hasSuffix(
                    " A command the sandbox stops may run again outside it without asking, unless "
                        + "it reads credentials, runs as administrator or runs what LOW cannot "
                        + "read."))
        var asks = s
        asks.alwaysAskToLeave = true
        #expect(
            W.tip(asks, mode: .allowAll, now: nil)
                .hasSuffix(" A command that leaves the sandbox asks first."))
        #expect(!W.tip(asks, mode: .acceptEdits, now: nil).contains("leaves"))
        let none = SessionSandbox(
            state: .unavailable, reason: "LOW_SANDBOX_MECHANISM is set to none")
        #expect(
            W.tip(none, mode: .allowAll, now: nil)
                == "Commands run outside the OS sandbox: there is none here "
                + "(LOW_SANDBOX_MECHANISM is set to none).")
        #expect(
            W.tip(SessionSandbox(state: .unavailable), mode: .ask, now: nil).hasSuffix(
                "(no mechanism)."))
        #expect(W.tip(SessionSandbox(state: .failed), mode: .ask, now: nil) == W.tipFailed)
        #expect(W.tip(SessionSandbox(state: .checking), mode: .ask, now: nil) == W.tipChecking)

        // Opened with the sandbox off; Settings has it on now.
        let now = SandboxStatus(state: .verified, enabled: true)
        let off = SessionSandbox()
        #expect(W.changedSince(off, now: now))
        #expect(
            W.tip(off, mode: .allowAll, now: now)
                == W.tipOff + " " + W.tipNewSessions)
        #expect(!W.changedSince(s, now: now))
        var allowlist = now
        allowlist.net = .allowlist
        #expect(W.changedSince(s, now: allowlist), "another network mode")
        #expect(!W.changedSince(off, now: SandboxStatus()))
    }

    @Test("Allow everything says the session's own sandbox, else what Settings say")
    func allowAll() {
        #expect(
            W.allowAllLine(on(.off))
                == .shield(
                    "Sandbox on: commands start inside it and can write only inside this "
                        + "project and cannot use the network. One the sandbox stops may run "
                        + "again outside it without asking, unless it reads credentials, runs as "
                        + "administrator or runs what LOW cannot read."))
        guard case .shield(let allow) = W.allowAllLine(on(.allowlist)) else {
            Issue.record("shield")
            return
        }
        #expect(allow.contains("and reach only the allowed domains."))
        var asks = on(.on)
        asks.alwaysAskToLeave = true
        #expect(
            W.allowAllLine(asks)
                == .shield(
                    "Sandbox on: commands start inside it and can write only inside this "
                        + "project. Leaving the sandbox still asks."))
        #expect(W.allowAllLine(SessionSandbox(state: .checking)) == .shield(W.allowAllChecking))
        #expect(
            W.allowAllLine(SessionSandbox())
                == .warning("Sandbox off: commands can change anything you can"))
        #expect(
            W.allowAllLine(SessionSandbox(state: .unavailable)) == .warning(W.allowAllUnavailable))
        #expect(W.allowAllLine(SessionSandbox(state: .failed)) == .warning(W.allowAllFailed))

        // The session's own beats what Settings say; without it, Settings'.
        let info = AllowAllInfo(sandbox: true, network: false)
        #expect(AllowAllWords.sandbox(info, session: SessionSandbox()) == .warning(W.allowAllOff))
        #expect(AllowAllWords.sandbox(info, session: nil) == W.allowAllLine(on(.off)))
        #expect(
            AllowAllWords.sandbox(AllowAllInfo(), session: nil) == .warning(W.allowAllOff))
    }

    @Test("the idle status line in Allow everything says the session's chip")
    func statusLine() {
        let fresh = ChatStatusLine.of(.fresh, elapsed: 0)
        #expect(
            fresh.allowingEverything(sandbox: on(.on)).spoken.hasPrefix(
                "Allow everything · sandbox on · network · Enter to send"))
        #expect(
            fresh.allowingEverything(sandbox: SessionSandbox(state: .unavailable)).spoken
                .hasPrefix("Allow everything · sandbox unavailable"))
        #expect(
            fresh.allowingEverything(sandbox: nil).spoken.hasPrefix(
                "Allow everything · Enter to send"))
    }

    @Test("a command that ran outside is marked only in a sandboxed session, once it ran")
    func rowMark() throws {
        #expect(W.outsideMark(on(.off), outside: true) == "outside the sandbox")
        #expect(W.outsideMark(SessionSandbox(state: .checking), outside: true) != nil)
        #expect(W.outsideMark(on(.off), outside: false) == nil)
        #expect(W.outsideMark(SessionSandbox(), outside: true) == nil)
        #expect(W.outsideMark(SessionSandbox(state: .unavailable), outside: true) == nil)
        #expect(W.outsideMark(nil, outside: true) == nil)
        #expect(W.withMark("exit 1", W.outside) == "exit 1 · outside the sandbox")
        #expect(W.withMark("", "m") == "m")
        #expect(W.withMark("exit 0", nil) == "exit 0")

        let cells = [
            Cell(index: 0, version: 1, kind: .tool, title: "bash npm i", outsideSandbox: true),
            Cell(index: 1, version: 1, kind: .tool, title: "bash ls"),
        ]
        let model = SessionModel(id: Kit.id, client: FakeHost(), env: .testing())
        model.reset(
            Kit.state(Status(model: "m", sandbox: on(.off)), cells: cells))
        let t = model.transcript
        let outside = try #require(t.cell(at: 0))
        let inside = try #require(t.cell(at: 1))
        #expect(t.outsideMark(outside, state: .done) == "outside the sandbox")
        #expect(t.outsideMark(outside, state: .running) == "outside the sandbox")
        #expect(t.outsideMark(outside, state: .waiting) == nil)
        #expect(t.outsideMark(outside, state: .denied) == nil)
        #expect(t.outsideMark(inside, state: .done) == nil)
        model.reset(Kit.state(Status(model: "m", sandbox: SessionSandbox()), cells: cells))
        #expect(try t.outsideMark(#require(t.cell(at: 0)), state: .done) == nil)
        model.reset(Kit.state(Status(model: "m"), cells: cells))
        #expect(try t.outsideMark(#require(t.cell(at: 0)), state: .done) == nil)
    }

    @Test("the composer's chip and tooltip follow the session's sandbox and mode")
    func composerChip() throws {
        let env = AppEnvironment.testing(hello: try Kit.hello())
        env.info.sandbox = SandboxStatus(state: .verified, enabled: true)
        let composer = try Kit.composer(
            FakeHost(), Kit.state(Status(mode: .allowAll, model: "m", sandbox: on(.off))),
            env: env)
        #expect(composer.sandboxChip?.text == "sandbox on")
        #expect(composer.sandboxTip.hasSuffix(W.tipLeave))
        let off = try Kit.composer(
            FakeHost(), Kit.state(Status(model: "m", sandbox: SessionSandbox())), env: env)
        #expect(off.sandboxChip?.text == "sandbox off")
        #expect(off.sandboxTip == W.tipOff + " " + W.tipNewSessions)
        let older = try Kit.composer(FakeHost(), Kit.state(Status(model: "m")), env: env)
        #expect(older.sandboxChip == nil)
    }

    @Test("a background command outside the sandbox says so after its status")
    func processMark() {
        let p = ProcessView(
            id: "b1", call: "toolu_07", command: "npm run dev", startedMs: 1_000_000, lines: 0,
            bytes: 0, cell: 1)
        let status = { (s: SessionSandbox?) in
            ProcessWords.detail(p, cell: 1, nowMs: 1_001_000, sandbox: s).facts[0].value
        }
        #expect(status(on(.off)).hasSuffix(" · outside the sandbox"))
        #expect(!status(nil).contains("outside"))
        #expect(!status(SessionSandbox()).contains("outside"))
        var inside = p
        inside.sandboxed = true
        #expect(
            !ProcessWords.detail(inside, cell: 1, nowMs: 1_001_000, sandbox: on(.off)).facts[0]
                .value.contains("outside"))
    }
}
