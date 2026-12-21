import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// A link to a file in a message opens the file, from any form its destination takes: a
/// `low:file:` reference, a `file:` URL, an absolute, relative or `~/` path.
@MainActor
@Suite("Links to files in the transcript")
struct TranscriptFileLinksTests {
    let id: SessionID = "s1"

    /// A session whose folder is `cwd`, with no cells; `changes` are text files it changed,
    /// `binary` binary ones.
    private func session(cwd: String, changes: [String] = [], binary: [String] = []) -> (
        SessionModel, RecordingURLOpener
    ) {
        let env = AppEnvironment.testing()
        let model = SessionModel(id: id, client: FakeHost(), env: env)
        let text = changes.map { ChangedFile(path: $0, added: 1, removed: 0) }
        let made = binary.map {
            ChangedFile(path: $0, created: true, added: 0, removed: 0, hunks: 0, binary: true)
        }
        model.reset(
            SessionState(
                id: id, seq: 0, cwd: cwd, totalCells: 0, cells: [],
                status: Status(model: "local/m"), changes: text + made))
        return (model, env.urls as! RecordingURLOpener)
    }

    /// A temporary session folder holding `out dir/my clip.mp4`.
    private func folder() throws -> URL {
        let root = FileManager.default.temporaryDirectory
            .appendingPathComponent("low-links-\(UUID().uuidString)", isDirectory: true)
        let out = root.appendingPathComponent("out dir", isDirectory: true)
        try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
        try Data("clip".utf8).write(to: out.appendingPathComponent("my clip.mp4"))
        return root
    }

    @Test("the path a link names: no scheme or file:, decoded once; other links name none")
    func paths() {
        func path(_ href: String) -> String? {
            URL(string: href).flatMap(TranscriptModel.filePath(of:))
        }
        #expect(path("out/clip.mp4") == "out/clip.mp4")
        #expect(path("/Users/me/clip.mp4") == "/Users/me/clip.mp4")
        #expect(path("~/clip.mp4") == "~/clip.mp4")
        #expect(path("out/my%20clip.mp4") == "out/my clip.mp4")
        #expect(path("file:///Users/me/my%20clip.mp4") == "/Users/me/my clip.mp4")
        #expect(path("FILE:///tmp/a.txt") == "/tmp/a.txt")
        #expect(path("https://example.org/a.mp4") == nil)
        #expect(path("mailto:me@example.org") == nil)
        #expect(path("#usage") == nil)
    }

    @Test("a real file under a folder with a space opens from each form of link")
    func everyForm() throws {
        let root = try folder()
        defer { try? FileManager.default.removeItem(at: root) }
        let clip = root.appendingPathComponent("out dir/my clip.mp4").path
        let (model, urls) = session(cwd: root.path)
        let transcript = model.transcript
        let links = [
            "out%20dir/my%20clip.mp4",
            "low:file:out%20dir/my%20clip.mp4",
            "low:file:out%20dir/my%20clip.mp4:3",
            URL(fileURLWithPath: clip).absoluteString,
            clip.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? clip,
        ]
        for link in links {
            transcript.open(try #require(URL(string: link), "\(link)"))
        }
        #expect(urls.opened.map(\.path) == Array(repeating: clip, count: links.count))
        #expect(urls.opened.allSatisfy { $0.isFileURL })
        #expect(urls.revealed.isEmpty)
    }

    @Test("a low:file: link to a file named with a colon opens that file, at any line")
    func colonInName() throws {
        let root = try folder()
        defer { try? FileManager.default.removeItem(at: root) }
        let notes = root.appendingPathComponent("notes:12")
        try Data().write(to: notes)
        let (model, urls) = session(cwd: root.path)
        for link in ["low:file:notes%3A12", "low:file:notes%3A12:3", "low:file:notes%3A12:3-9"] {
            model.transcript.open(try #require(URL(string: link), "\(link)"))
        }
        #expect(urls.opened.map(\.path) == Array(repeating: notes.path, count: 3))
    }

    @Test("~/ is the home folder; a relative path is the session's folder's")
    func homeAndRelative() throws {
        let (model, urls) = session(cwd: "/p")
        let transcript = model.transcript
        transcript.fileExists = { _ in true }
        transcript.open(try #require(URL(string: "~/Movies/clip.mp4")))
        transcript.open(try #require(URL(string: "out/../clip.mp4")))
        transcript.open(try #require(URL(string: "/abs/clip.mp4")))
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        #expect(
            urls.opened.map(\.path) == [
                home + "/Movies/clip.mp4", "/p/clip.mp4", "/abs/clip.mp4",
            ])
        // Web pages and mail still leave the window as they are.
        transcript.open(try #require(URL(string: "https://example.org/a b")))
        transcript.open(try #require(URL(string: "mailto:me@example.org")))
        #expect(urls.opened.suffix(2).map(\.scheme) == ["https", "mailto"])
    }

    @Test("a file that is not there is said in a toast and not opened")
    func missing() throws {
        let root = try folder()
        defer { try? FileManager.default.removeItem(at: root) }
        let (model, urls) = session(cwd: root.path)
        var toasts: [String] = []
        model.transcript.onToast = { toasts.append($0) }
        model.transcript.open(try #require(URL(string: "out/gone.mp4")))
        #expect(toasts == ["Could not open out/gone.mp4: it is not there"])
        #expect(urls.opened.isEmpty && urls.revealed.isEmpty)
    }

    @Test("a file no application opens is shown in the file manager; a folder opens")
    func unknownTypeAndFolder() throws {
        let root = try folder()
        defer { try? FileManager.default.removeItem(at: root) }
        try Data().write(to: root.appendingPathComponent("data.zzq"))
        let (model, urls) = session(cwd: root.path)
        urls.unknownTypes = ["zzq"]
        model.transcript.open(try #require(URL(string: "data.zzq")))
        #expect(urls.revealed.map(\.path) == [root.appendingPathComponent("data.zzq").path])
        #expect(urls.opened.isEmpty)
        model.transcript.open(try #require(URL(string: "out%20dir")))
        #expect(urls.opened.map(\.path) == [root.appendingPathComponent("out dir").path])
    }

    @Test("a link to a file the session changed shows its diff, by either path")
    func changedFile() throws {
        let (model, urls) = session(cwd: "/p", changes: ["src/lib.rs"])
        let transcript = model.transcript
        transcript.onRequest = nil
        transcript.open(try #require(URL(string: "/p/src/lib.rs")))
        #expect(transcript.takeRequest() == .showDiff(path: "src/lib.rs"))
        transcript.open(try #require(URL(string: "low:file:src/lib.rs:4")))
        #expect(transcript.takeRequest() == .showDiff(path: "src/lib.rs"))
        #expect(urls.opened.isEmpty)
    }

    @Test("a binary file the session made opens as the file: its diff has no lines")
    func changedBinaryFile() throws {
        let root = try folder()
        defer { try? FileManager.default.removeItem(at: root) }
        let (model, urls) = session(cwd: root.path, binary: ["out dir/my clip.mp4"])
        let transcript = model.transcript
        transcript.onRequest = nil
        transcript.open(try #require(URL(string: "out%20dir/my%20clip.mp4")))
        #expect(transcript.takeRequest() == nil)
        transcript.open(try #require(URL(string: "low:file:out%20dir/my%20clip.mp4")))
        #expect(transcript.takeRequest() == nil)
        let clip = root.appendingPathComponent("out dir/my clip.mp4").path
        #expect(urls.opened.map(\.path) == [clip, clip])
    }
}
