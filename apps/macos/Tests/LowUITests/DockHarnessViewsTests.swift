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

    @Test("queued rows offer Send now while a turn runs; the add menu starts with Attach files")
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
        var attached = 0
        let menu = AddButton.menu(insert: { _ in }, attach: { attached += 1 })
        #expect(
            titles(menu) == [
                "Attach files…", "Mention a file", "Command", "Remember a note in LOW.md",
            ])
        if case .separator = menu[1] {} else { Issue.record("no separator after Attach files…") }
        if case .item(let first) = menu[0] {
            #expect(first.icon == .paperclip)
            first.action()
        }
        #expect(attached == 1)
        #expect(SentImages.words(1) == "1 image" && SentImages.words(3) == "3 images")
        #expect(ModePicker.menuWidth == 320)
    }

    @Test("the tray, its choice row, the profile choice and the model picker's popover draw")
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
        host.replyAttach(plans: [
            FakeHost.demoFiles[0].blob: FilePlan(
                sent: .native, tokens: 310_000, bytes: 9_400_000,
                facts: "PDF · 212 pages · ≈ 310K tok", level: .warn,
                note: "manual.pdf is about 310K tokens; this chat has room for 182K.",
                short: "too long for this chat",
                offers: [
                    Offer(id: .text, label: "Send as text (96K tok)"),
                    Offer(id: .remove, label: "Remove"),
                ])
        ])
        composer.attach([
            URL(fileURLWithPath: "/d/manual.pdf"), URL(fileURLWithPath: "/d/screenshot.png"),
        ])
        await composer.settle()
        #expect(composer.choiceRows.count == 1)
        #expect(draws(ComposerTray(model: composer)))
        #expect(draws(ChoiceRows(model: composer)))
        #expect(draws(ComposerView(model: composer)))
        #expect(
            TrayTile.menu(composer.files[0], model: composer) { _ in }.compactMap { entry in
                if case .item(let item) = entry { return item.title }
                return nil
            } == [
                "Preview", "Automatic", "The original", "Text only", "Pages as images…",
                "Choose pages…", "Show in the file manager", "Remove",
            ])
        #expect(draws(DropWords(words: "Drop to attach 2 files")))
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
