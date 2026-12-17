import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// Allow everything (6.15): a confirmed project switches at once; otherwise the dialog asks,
/// and only its "Allow everything" records the confirmation and sends `set_mode`.
@MainActor
@Suite("Allow everything")
struct AllowAllTests {
    let parsekit: ProjectID = "5c1e0a9f3b7d"
    let session: SessionID = "20261127-0915-k3f9aq"

    private func modes(_ host: FakeHost) -> [JSONValue] {
        host.params(of: "session.op").map { $0["op"] ?? .null }
    }

    @Test("the dialog asks, Cancel changes nothing, Allow everything confirms then switches")
    func dialog() async throws {
        let host = FakeHost()
        host.replyAllowAll(AllowAllInfo(askRules: ["bash(git push*)"]))
        host.reply(RPC.SessionOp.self, with: Empty())
        let model = AllowAllModel(client: host)

        try await model.choose(session: session, project: parsekit)
        #expect(model.asking?.info.askRules == ["bash(git push*)"])
        model.cancel()
        #expect(model.asking == nil)
        #expect(modes(host).isEmpty)

        try await model.choose(session: session, project: parsekit)
        try await model.confirm()
        #expect(model.asking == nil)
        #expect(host.params(of: "permissions.ack_allow_all") == [["project": "5c1e0a9f3b7d"]])
        let setMode: JSONValue = ["type": "set_mode", "data": ["mode": "allow-all"]]
        #expect(modes(host) == [setMode])

        // Confirmed now: the next choice switches without a dialog.
        try await model.choose(session: session, project: parsekit)
        #expect(model.asking == nil)
        #expect(modes(host) == [setMode, setMode])

        try await model.forget()
        try await model.choose(session: session, project: parsekit)
        #expect(model.asking != nil, "asked again after Forget confirmations")
    }

    @Test("the dialog's words follow 6.15: the sandbox, what still asks, what is blocked")
    func words() {
        var info = AllowAllInfo(
            acked: false, sandbox: true, network: false, askRules: ["bash(git push*)", "x"],
            denyRules: [])
        #expect(AllowAllWords.title(project: "api-server") == "Allow everything in api-server?")
        #expect(
            AllowAllWords.sandbox(info, session: nil)
                == .shield(
                    "Sandbox on: commands start inside it and can write only inside this project "
                        + "and cannot use the network. One the sandbox stops may run again "
                        + "outside it without asking, unless it reads credentials, runs as "
                        + "administrator or runs what LOW cannot read."))
        #expect(
            AllowAllWords.stillAsked(info)
                == "Still asked: erasing a disk or your home folder; your 2 \"ask first\" rules.")
        #expect(AllowAllWords.stillBlocked(info) == "Still blocked: keys and credentials.")
        info.sandbox = false
        info.askRules = []
        info.denyRules = ["read(.env)"]
        #expect(
            AllowAllWords.sandbox(info, session: nil)
                == .warning("Sandbox off: commands can change anything you can"))
        #expect(
            AllowAllWords.stillAsked(info) == "Still asked: erasing a disk or your home folder.")
        #expect(
            AllowAllWords.stillBlocked(info)
                == "Still blocked: keys and credentials; your deny rules.")
    }
}
