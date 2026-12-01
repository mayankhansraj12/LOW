import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// "Add a model from Hugging Face": its size. The dialog used to frame its content 560
/// wide inside a 440 dialog (400 inside the padding), so the field and the file table ran
/// past its right edge and were cut off.
@MainActor
@Suite("Add a model from Hugging Face")
struct HfDialogTests {
    static let link =
        "https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF/blob/main/Qwen3VL-4B-Instruct-Q4_K_M.gguf"

    static let files = RepoFiles(
        repo: "Qwen/Qwen3-VL-4B-Instruct-GGUF",
        files: [
            RepoFile(
                label: "Qwen3VL-4B-Instruct-Q4_K_M.gguf", size: 2_497_000_000, fit: .fits,
                ctx: 65536),
            RepoFile(
                label: "Qwen3VL-4B-Instruct-F16-00001-of-00002.gguf (2 parts)",
                size: 8_050_000_000, fit: .tight, ctx: 8192, kv: "q8_0"),
        ], recommended: 0)

    /// The size the view takes when offered `width`.
    private func size(_ view: some View, offered width: CGFloat, _ look: Look) -> CGSize? {
        let renderer = ImageRenderer(content: view.look(look))
        renderer.scale = 1
        renderer.proposedSize = ProposedViewSize(width: width, height: nil)
        guard let cg = renderer.cgImage else { return nil }
        return CGSize(width: cg.width, height: cg.height)
    }

    @Test("its width: wide for the file table, never wider than the window")
    func width() {
        #expect(HfDialog.width(window: nil) == HfDialog.wide)
        #expect(HfDialog.width(window: 1280) == HfDialog.wide)
        for window in [640, 641, 700, 800, 1280, 2560] as [CGFloat] {
            let w = HfDialog.width(window: window)
            #expect(w <= window - 2 * Tokens.Space.sp20, "\(window)")
            #expect(w >= Tokens.Layout.dialogW, "\(window)")
        }
        // Narrower than any window LOW opens: still within it.
        for window in [300, 440, 480] as [CGFloat] {
            #expect(HfDialog.width(window: window) <= window, "\(window)")
        }
        #expect(DialogShell<EmptyView, EmptyView>.inner(600) == 560)
    }

    @Test("the dialog is as wide as it says, and its content fits inside the padding")
    func contentFits() throws {
        for look in sampleLooks {
            for width in [HfDialog.wide, Tokens.Layout.dialogW] {
                let inner = DialogShell<EmptyView, EmptyView>.inner(width)
                for (text, files) in [
                    ("", nil), (Self.link, nil), (Self.link, Self.files), ("qwen 4b", nil),
                ] as [(String, RepoFiles?)] {
                    let empty: HfCheck = text.isEmpty ? .empty : .notAddress
                    let check = HfAddress.parse(text).map { HfCheck.ready($0) } ?? empty
                    let form = HfForm(
                        address: .constant(text), check: check, files: files, picked: 0,
                        pick: { _ in }, submit: {})
                    let got = try #require(size(form, offered: inner, look))
                    #expect(got.width <= inner, "\(text) \(width) \(look.textScale)")
                }
            }
            // The old frame: 560 inside 400.
            let old = try #require(
                size(Color.clear.frame(width: 560, height: 1), offered: 400, look))
            #expect(old.width > 400)
        }
        let models = ModelsModel(client: FakeHost(), env: AppEnvironment.testing())
        let dialog = try #require(
            renderedSize(
                HfDialog(model: models, address: .constant(Self.link), close: {}), Look()))
        #expect(dialog.width == HfDialog.wide)
    }

    @Test("the status line: the paste hint while empty, then the check's line")
    func statusLine() {
        #expect(HfStatusLine(check: .empty).text == "Paste with ⌘V")
        #expect(HfStatusLine(check: .notAddress).text == ModelsWords.hfNotAddress)
        let a = HfAddress(repo: "a/b", spec: "a/b")
        #expect(HfStatusLine(check: .ready(a)).text == "✓ a/b")
        #expect(HfStatusLine(check: .looking(a)).text == "Looking up…")
    }
}
