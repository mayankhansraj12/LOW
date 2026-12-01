import Foundation
import LowClient
import LowProtocol
import Testing

@testable import LowModels

/// "Add a model from Hugging Face": the reader and the words agree with `low_view`'s
/// (`tests/fixtures/ui/hf-address.json`, `tests/fixtures/ui/words.json`).
@MainActor
@Suite("Hugging Face addresses")
struct HfAddressTests {
    private func ui(_ name: String) throws -> [String: Any] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("tests/fixtures/ui/\(name)")
        return try #require(
            try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
    }

    @Test("the dialog's words are low_view's (words.json)")
    func words() throws {
        let words = try #require(try ui("words.json")["words"] as? [String: String])
        let ours: [String: String] = [
            "ADD_FROM_HF": ModelsWords.addFromHuggingFace, "HF_TITLE": ModelsWords.hfTitle,
            "HF_WHAT": ModelsWords.hfWhat, "HF_WHERE": ModelsWords.hfWhere,
            "HF_FOR_EXAMPLE": ModelsWords.hfForExample,
            "HF_EXAMPLE_LINK": ModelsWords.hfExampleLink,
            "HF_EXAMPLE_NAME": ModelsWords.hfExampleName, "HF_GGUF_ONLY": ModelsWords.hfGGUFOnly,
            "HF_FIELD": ModelsWords.hfField, "HF_PLACEHOLDER": ModelsWords.hfPlaceholder,
            "HF_NOT_ADDRESS": ModelsWords.hfNotAddress, "HF_LOOKING": ModelsWords.hfLooking,
            "HF_FILES": ModelsWords.hfFiles, "HF_FILES_ONE": ModelsWords.hfFilesOne,
            "HF_PICK": ModelsWords.hfPick, "HF_NO_GGUF": ModelsWords.hfNoGGUF,
            "HF_NO_REPO": ModelsWords.hfNoRepo, "HF_NO_FILE": ModelsWords.hfNoFile,
            "HF_UNREACHABLE": ModelsWords.hfUnreachable, "HF_PASTE": ModelsWords.hfPaste,
            "LOOK_UP": ModelsWords.lookUp,
        ]
        for (name, text) in ours {
            #expect(words[name] == text, "\(name)")
        }
        #expect(ModelsWords.hfPasteHint == "Paste with ⌘V")
    }

    @Test("every address of hf-address.json reads as low_view reads it")
    func addresses() throws {
        let cases = try #require(try ui("hf-address.json")["addresses"] as? [[String: Any]])
        #expect(cases.count >= 17)
        for c in cases {
            let text = try #require(c["text"] as? String)
            let a = HfAddress.parse(text)
            #expect(a?.repo == c["repo"] as? String, "\(text)")
            #expect(a?.file == c["file"] as? String, "\(text)")
            #expect(a?.spec == c["spec"] as? String, "\(text)")
            let check: HfCheck = a.map { .ready($0) } ?? .notAddress
            #expect(check.line == c["line"] as? String, "\(text)")
        }
    }

    @Test("every failure of hf-address.json has low_view's words")
    func failures() throws {
        let cases = try #require(try ui("hf-address.json")["failures"] as? [[String: Any]])
        #expect(cases.count >= 7)
        for c in cases {
            let repo = try #require(c["repo"] as? String)
            let error = try #require(c["error"] as? String)
            let words = HfAddress.failure(repo: repo, error: error)
            #expect(words == c["words"] as? String, "\(error)")
        }
        #expect(HfAddress.failure(repo: "a/b", error: "  ") == ModelsWords.hfUnreachable)
    }

    @Test("more addresses: the reader's edges, as low_view's own tests list them")
    func edges() {
        let q = "Qwen/Qwen3-VL-4B-Instruct-GGUF"
        for text in [
            "  \(q)  ", "http://www.huggingface.co/\(q)", "huggingface.co/\(q)",
            "https://huggingface.co/\(q)#use",
        ] {
            #expect(HfAddress.parse(text) == HfAddress(repo: q, spec: q), "\(text)")
        }
        for text in [
            "", "   ", "Qwen/Qwen3 VL", "https://huggingface.co/Qwen",
            "https://huggingface.co/models?search=qwen", ".a/b", "a/b:",
        ] {
            #expect(HfAddress.parse(text) == nil, "\(text)")
        }
    }

    @Test("the check follows the text and the lookup of its spec")
    func check() {
        let models = ModelsModel(client: FakeHost(), env: AppEnvironment.testing())
        #expect(models.hfCheck(" ") == .empty)
        #expect(models.hfCheck("qwen 4b").tone == .muted)
        #expect(!models.hfCheck("qwen 4b").canLookUp)
        let link =
            "https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF/blob/main/Qwen3VL-4B-Instruct-Q4_K_M.gguf"
        let spec = "Qwen/Qwen3-VL-4B-Instruct-GGUF/blob/main/Qwen3VL-4B-Instruct-Q4_K_M.gguf"
        let ready = models.hfCheck(link)
        #expect(ready.address?.spec == spec)
        #expect(ready.tone == .good)
        #expect(ready.canLookUp)
        // The lookup is of the spec, not of the text as typed.
        models.lookup = .reading(spec: spec)
        #expect(models.hfCheck(link).line == "Looking up…")
        #expect(!models.hfCheck(link).canLookUp)
        #expect(models.hfCheck("a/b") == .ready(HfAddress(repo: "a/b", spec: "a/b")))
        models.lookup = .failed(spec: spec, message: "cannot reach https://huggingface.co")
        #expect(models.hfCheck(link).line == ModelsWords.hfUnreachable)
        #expect(models.hfCheck(link).tone == .problem)
        models.lookup = .files(
            spec: spec,
            RepoFiles(
                repo: "Qwen/Qwen3-VL-4B-Instruct-GGUF",
                files: [RepoFile(label: "Qwen3VL-4B-Instruct-Q4_K_M.gguf", size: 1, fit: .fits)]))
        #expect(
            models.hfCheck(link).line
                == "✓ Qwen/Qwen3-VL-4B-Instruct-GGUF · Qwen3VL-4B-Instruct-Q4_K_M.gguf · 1 GGUF file"
        )
        #expect(HfAddress.filesWords(5) == "5 GGUF files")
    }
}
