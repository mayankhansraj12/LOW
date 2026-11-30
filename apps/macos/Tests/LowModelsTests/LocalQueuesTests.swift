import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The two sessions of `tests/fixtures/bridge/queue.jsonl`.
private let first: SessionID = "20261128-1010-m4d2qa"
private let second: SessionID = "20261128-1012-x7p3vd"

/// The `app.event` lines of a fixture, as the app gets them.
private func appEvents(_ name: String) throws -> [AppEvent] {
    var url = URL(fileURLWithPath: #filePath)
    for _ in 0..<5 { url.deleteLastPathComponent() }
    url.appendPathComponent("tests/fixtures/bridge/\(name).jsonl")
    let text = try String(contentsOf: url, encoding: .utf8)
    var out: [AppEvent] = []
    for line in text.split(separator: "\n") where !line.isEmpty {
        let object = try JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any]
        guard let msg = object?["msg"] as? [String: Any],
            msg["method"] as? String == "app.event", let params = msg["params"]
        else { continue }
        let data = try JSONSerialization.data(withJSONObject: params)
        out.append(try JSONDecoder().decode(AppEvent.self, from: data))
    }
    return out
}

private func meter(used: Int, secs: Double) -> ContextMeter {
    var m = ContextMeter()
    m.window = 65_536
    m.used = used
    m.readTps = secs > 0 ? Double(used) / secs : 0
    m.fullRereadSecs = secs
    return m
}

@MainActor
@Suite("Sessions queued for a local model")
struct LocalQueuesTests {
    @Test("the queue fixture replays: queued behind the first session, then not")
    func replay() throws {
        let env = AppEnvironment.testing()
        let queues = LocalQueues.of(env)
        #expect(LocalQueues.of(env) === queues, "one per environment")
        queues.title = { $0 == first ? "Fix flaky parser test" : nil }
        let model = StatusModel(session: second, client: FakeHost(), env: env)
        model.reset(
            DockTestKit.state(
                Status(
                    busy: true, phase: .reading, model: "local/granite-4.2-3b",
                    meter: meter(used: 18_000, secs: 150))))
        var said: [String?] = []
        for event in try appEvents("queue") {
            queues.apply(.app(event))
            said.append(model.line(at: Date())?.spoken)
        }
        let behind =
            "Queued for granite-4.2-3b · behind \"Fix flaky parser test\" · will re-read 18K tok, about 2.5 min"
        #expect(said.prefix(3) == [behind, behind, behind])
        #expect(said.dropFirst(3).allSatisfy { $0?.hasPrefix("Queued") == false })
        #expect(queues.queues["granite-4.2-3b"] == .init(cached: second))
        // Queued, the line has the clock and Esc still stops the turn.
        queues.apply(
            .app(.queue(model: "granite-4.2-3b", holder: first, waiting: [second])))
        let line = try #require(model.line(at: Date()))
        #expect(line.glyph == .clock && line.stops)
        #expect(!model.ticks)
    }

    @Test("an approval with its model lent says so")
    func lent() {
        let env = AppEnvironment.testing()
        let queues = LocalQueues.of(env)
        let model = StatusModel(session: first, client: FakeHost(), env: env)
        let approval = PendingView.approval(
            PendingView.Approval(
                id: 1, title: "bash touch made.txt", kind: .execute, previewKind: .command))
        model.reset(
            DockTestKit.state(
                Status(busy: true, phase: .waiting, model: "local/granite-4.2-3b"),
                pending: [approval]))
        #expect(model.line(at: Date())?.text == "Waiting for your approval")
        queues.apply(.app(.queue(model: "granite-4.2-3b", holder: second)))
        #expect(
            model.line(at: Date())?.spoken
                == "Waiting for your approval · the model is serving another session")
        // A cloud model is never queued.
        model.reset(DockTestKit.state(Status(busy: true, phase: .waiting, model: "openai/gpt")))
        #expect(model.line(at: Date())?.spoken.hasSuffix("another session") == false)
    }

    @Test("before sending, the status line prices reading the conversation again")
    func cacheNote() {
        let env = AppEnvironment.testing()
        let queues = LocalQueues.of(env)
        let model = StatusModel(session: second, client: FakeHost(), env: env)
        model.reset(
            DockTestKit.state(
                Status(model: "local/granite-4.2-3b", meter: meter(used: 18_000, secs: 150))))
        #expect(model.hint == nil, "nothing known of the model")
        queues.apply(.app(.queue(model: "granite-4.2-3b", holder: first)))
        queues.apply(.app(.queue(model: "granite-4.2-3b")))
        #expect(
            model.hint
                == "This session is not in the model's cache: about 2.5 min to re-read 18K tokens."
        )
        queues.apply(.app(.queue(model: "granite-4.2-3b", holder: second)))
        queues.apply(.app(.queue(model: "granite-4.2-3b")))
        #expect(model.hint == nil, "its own prompt is in the cache")
    }
}
