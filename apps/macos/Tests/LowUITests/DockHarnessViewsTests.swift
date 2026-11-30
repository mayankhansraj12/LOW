import AppKit
import Foundation
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// The general harness drawn in the composer and the transcript (plan-finish F5).
extension DockViewsTests {
    private func draws(_ view: some View, width: CGFloat = 720) -> Bool {
        let renderer = ImageRenderer(content: view.frame(width: width).look(Look()))
        renderer.scale = 1
        return renderer.cgImage != nil
    }

    @Test("queued rows offer Send now while a turn runs; the add menu offers images with vision")
    func harnessControls() {
        var steered: [Int] = []
        let rows = QueuedRows(
            rows: [ComposerQueuedRow(id: 9, text: "Also run clippy")], takeBack: { _ in },
            sendNow: { steered.append($0) })
        #expect(draws(rows))
        rows.sendNow?(9)
        #expect(steered == [9])
        #expect(QueuedRows.sendNowName == "Send now")

        func titles(_ entries: [MenuEntry]) -> [String] {
            entries.compactMap { entry in
                if case .item(let item) = entry { return item.title }
                return nil
            }
        }
        #expect(titles(AddButton.menu(insert: { _ in })).count == 3)
        #expect(
            titles(AddButton.menu(insert: { _ in }, attachImage: {})).last == "Attach an image…")
        #expect(ImageChip.name("/k/paste/paste-1.png") == "Image paste-1.png")
        #expect(SentImages.words(1) == "1 image" && SentImages.words(3) == "3 images")
        #expect(ModePicker.menuWidth == 320)
    }

    @Test("the image chips, the profile choice and the model picker's popover draw")
    func harnessViews() async throws {
        let host = FakeHost()
        host.replyHarness()
        let composer = ComposerModel(session: "s1", client: host, env: .testing())
        composer.reset(
            SessionState(
                id: "s1", cwd: "/p", totalCells: 0, cells: [],
                status: Status(model: "anthropic/claude-opus-5-5", vision: true)))
        await composer.loadProfiles()
        let profiles = try #require(composer.profileChoice)
        #expect(draws(ProfileChoice(model: composer, profiles: profiles)))
        #expect(draws(ComposerView(model: composer)))
        let chips = ImageChips(
            images: [ComposerImage(id: 1, path: "/k/paste/paste-1.png", bytes: 10)]) { _ in }
        #expect(draws(chips))
        #expect(draws(ModelPickerPanel(model: composer) {}, width: ModelPicker.width))
    }
}

extension TranscriptViewTests {
    @Test("a block's menu holds its reference items; a reference in prose is a neutral chip")
    func references() throws {
        let session = SessionModel(id: "s", client: FakeHost(), env: .testing())
        session.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: 2,
                cells: [
                    Cell(index: 0, version: 1, kind: .user, text: "Fix it", item: 1, handle: "#1"),
                    Cell(
                        index: 1, version: 1, kind: .assistant,
                        blocks: [
                            Block(
                                .paragraph,
                                [Span("See "), Span("#1.2", .ref, href: "low:#1.2")])
                        ], item: 2, handle: "#1"),
                ], status: Status(model: "local/m")))
        let transcript = session.transcript
        let titles = BlockMenu.entries(transcript, transcript.cells[0]).compactMap { entry in
            if case .item(let item) = entry { return item.title }
            return nil
        }
        #expect(titles == ["Copy reference", "Copy link", "Quote in reply", "Fork from here"])
        #expect(TranscriptA11y.copyReference("#1") == "Copy reference #1")
        #expect(TranscriptA11y.reference("src/x.rs:40") == "src/x.rs:40, reference")
        let text = MarkdownRenderer(look: Look()).inline(
            [Span("#1.2", .ref, href: "low:#1.2")], role: .body, color: .assistant)
        let run = try #require(text.runs.first)
        #expect(run.link == URL(string: "low:#1.2"))
        let view = TranscriptView(model: transcript)
        let renderer = ImageRenderer(content: view.frame(width: 800, height: 600).look(Look()))
        #expect(renderer.cgImage != nil)
    }
}
