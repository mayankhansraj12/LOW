import AppKit
import LowClient
import LowModels
import LowProtocol
import LowUI
import SwiftUI
import Testing

@MainActor
@Suite("Views render with fixture data")
struct SmokeTests {
    /// The tools fixture up to its first approval: the user's message, the mention's notice,
    /// the plan's tool cell, an answer and the edit's tool cell, with the edit pending.
    private func toolsSession() async throws -> SessionModel {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("chat_tools_approval"), on: host)
        let model = SessionModel(id: "20261127-0931-r7c2xd", client: host, env: .testing())
        try await model.attach()
        host.start { events in
            for case .session(let u) in events { model.apply(u) }
        }
        try await model.composer.send("Fix it.")
        await host.settle()
        return model
    }

    private func renders(_ view: some View, width: CGFloat = 800, height: CGFloat = 600) -> Bool {
        ImageRenderer(content: view.frame(width: width, height: height)).nsImage != nil
    }

    /// Lay a view out in an offscreen window, as the app would.
    private func hosted(_ view: some View) -> NSView {
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: 900, height: 600), styleMask: [.titled],
            backing: .buffered, defer: true)
        let host = NSHostingView(rootView: view)
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        return host
    }

    @Test("each pane renders")
    func panes() async throws {
        let model = try await toolsSession()
        #expect(model.transcript.cells.map(\.kind) == [.user, .notice, .tool, .assistant, .tool])
        #expect(!model.approvals.pending.isEmpty)
        #expect(renders(TranscriptView(model: model.transcript)))
        #expect(renders(ApprovalsView(model: model.approvals)))
        #expect(renders(ComposerView(model: model.composer)))
        #expect(renders(StatusBarView(model: model.status)))
        #expect(renders(InspectorView(model: model.inspector)))
        #expect(renders(TerminalView(model: model.terminal)))
    }

    @Test("the session screen and the root view lay out in a window")
    func screens() async throws {
        let model = try await toolsSession()
        #expect(hosted(SessionScreen(model: model)).frame.width == 900)
        model.viewMode = .terminal
        _ = hosted(SessionScreen(model: model))

        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("chat_basic"), on: host)
        let app = AppModel(client: host, env: .testing())
        _ = hosted(RootView(model: app))
        await app.start()
        await app.select("20261127-0915-k3f9aq")
        _ = hosted(RootView(model: app))
        #expect(app.sessions.model(for: "20261127-0915-k3f9aq")?.transcript.cells.count == 2)
    }

    @Test("the terminal pane shows a frame as text")
    func terminal() async throws {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("term_basic"), on: host)
        let model = SessionModel(id: "20261127-0915-k3f9aq", client: host, env: .testing())
        try await model.terminal.open(cols: 80, rows: 24)
        #expect(model.terminal.text.contains("What does this project do?"))
        #expect(renders(TerminalView(model: model.terminal), width: 700, height: 500))
    }
}
