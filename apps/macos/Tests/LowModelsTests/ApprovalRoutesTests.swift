import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// One request for several sub-agents.
@MainActor
@Suite("Approvals and modes: the routes the engine takes")
struct ApprovalRoutesTests {
    typealias Kit = DockTestKit

    @Test("sub-agents that ask the same wait on one request: each of their rows waits")
    func oneRequestSeveralAgents() {
        let shared = PendingView.approval(
            PendingView.Approval(
                id: 7, title: "bash cat /etc/hosts", kind: .execute, previewKind: .command,
                agent: "Job one", call: "t1"))
        let state = { (call: String, requests: [RequestID]) in
            ToolCallState(
                streaming: true, summary: nil, pending: [shared], call: call, requests: requests)
        }
        #expect(state("t1", []) == .waiting)
        #expect(state("t2", [7]) == .waiting, "named by its node's requests, not the call")
        #expect(state("t3", []) == .running)
    }
}
