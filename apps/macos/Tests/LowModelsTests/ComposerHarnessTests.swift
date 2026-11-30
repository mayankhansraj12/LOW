import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The general harness in the composer (plan-finish F5): Send now, images, the profile
/// choice, `#` completion, the load words and the two-line mode descriptions.
extension ComposerTests {
    /// A folder of its own under the temporary folder, for image files.
    static func folder(_ tag: String) throws -> URL {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent(
                "low-composer-\(tag)-\(ProcessInfo.processInfo.processIdentifier)")
        try? FileManager.default.removeItem(at: url)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    static let png = Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3])
    static let jpeg = Data([0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10])

    static func seeing(_ vision: Bool?, busy: Bool = false) -> Status {
        Status(busy: busy, model: "anthropic/claude-opus-5-5", vision: vision)
    }

    // MARK: Send now (F5-05)

    @Test("Send now steers the running turn with a queued row the host sent")
    func sendNow() async throws {
        let host = FakeHost()
        host.reply(RPC.SessionOp.self, with: Empty())
        var state = Kit.state(Self.seeing(nil, busy: true))
        state.queued = [QueuedMessage(id: 9, text: "Also run clippy")]
        let composer = try Kit.composer(host, state)
        #expect(composer.canSendNow)
        composer.sendNow(9)
        composer.sendNow(4)
        await composer.settle()
        let ops = try Kit.ops(host).map { try $0.decode(Op.self) }
        #expect(ops == [.steer(text: "Also run clippy", queued: 9)])
        // Idle, or with the composer's own rows (no engine ids), nothing steers.
        var idle = Kit.state()
        idle.queued = [QueuedMessage(id: 9, text: "Also run clippy")]
        #expect(try !Kit.composer(FakeHost(), idle).canSendNow)
        #expect(try !Kit.composer(FakeHost(), Kit.state(Self.seeing(nil, busy: true))).canSendNow)
    }

    // MARK: Images (F5-07)

    @Test("an image is taken only with vision, as a PNG or JPEG of at most 5 MB")
    func attachImages() throws {
        let dir = try Self.folder("attach")
        let png = dir.appendingPathComponent("shot.png")
        let jpg = dir.appendingPathComponent("photo.jpg")
        let text = dir.appendingPathComponent("notes.png")
        let big = dir.appendingPathComponent("big.png")
        try Self.png.write(to: png)
        try Self.jpeg.write(to: jpg)
        try Data("hello".utf8).write(to: text)
        try Self.png.write(to: big)
        let handle = try FileHandle(forWritingTo: big)
        try handle.truncate(atOffset: UInt64(ComposerImages.maxBytes + 1))
        try handle.close()

        let blind = try Kit.composer(FakeHost(), Kit.state(Self.seeing(false)))
        #expect(!blind.vision)
        #expect(blind.attach([png]) == 0)
        #expect(blind.images.isEmpty && blind.statusHint == "This model does not read images")

        let composer = try Kit.composer(FakeHost(), Kit.state(Self.seeing(true)))
        #expect(composer.vision)
        #expect(composer.attach([png, jpg, png]) == 2)
        #expect(composer.images.map(\.name) == ["shot.png", "photo.jpg"])
        #expect(composer.statusHint == nil)
        #expect(composer.attach([big]) == 0)
        #expect(composer.statusHint == "This image is 5.0 MB; the limit is 5 MB")
        // Typing clears the reason.
        Kit.type("look", into: composer)
        #expect(composer.statusHint == nil)
        #expect(composer.attach([text]) == 0)
        #expect(composer.imageNote == ComposerImages.notAnImage)
        composer.removeImage(composer.images[0].id)
        #expect(composer.images.map(\.name) == ["photo.jpg"])
        #expect(ComposerImages.tooBig(6_500_000) == "This image is 6.2 MB; the limit is 5 MB")
    }

    @Test("a message goes with its images as paths, and may be images alone")
    func sendImages() async throws {
        let dir = try Self.folder("send")
        let png = dir.appendingPathComponent("shot.png")
        try Self.png.write(to: png)
        let host = FakeHost()
        host.reply(RPC.SessionSend.self, with: SendResult(action: .sent))
        let composer = try Kit.composer(host, Kit.state(Self.seeing(true)))
        #expect(!composer.canSend)
        composer.attach([png])
        // An image alone is a message.
        #expect(composer.canSend)
        try await composer.send()
        #expect(
            host.params(of: "session.send")
                == [try Kit.json(#"{"id":"s1","text":"","images":[{"path":"\#(png.path)"}]}"#)])
        #expect(composer.images.isEmpty)
        // Without images the params are as before.
        Kit.type("thanks", into: composer)
        try await composer.send()
        #expect(
            host.params(of: "session.send").last == (try Kit.json(#"{"id":"s1","text":"thanks"}"#)))
    }

    @Test(
        "a pasted image is written to the paste folder and attached; a drop splits images from files"
    )
    func pasteAndDrop() throws {
        let dir = try Self.folder("paste")
        let composer = try Kit.composer(FakeHost(), Kit.state(Self.seeing(true)))
        composer.pasteFolder = dir.appendingPathComponent("paste")
        #expect(composer.paste(image: Self.png))
        #expect(composer.paste(image: Self.png))
        // The environment's clock is fixed at 1970-01-01 00:00:00 UTC.
        #expect(
            composer.images.map(\.name) == [
                "paste-19700101-000000.png", "paste-19700101-000000-2.png",
            ])
        #expect(FileManager.default.fileExists(atPath: composer.images[0].path))
        #expect(!composer.paste(image: Data("text".utf8)))
        #expect(composer.imageNote == ComposerImages.notAnImage)

        let shot = dir.appendingPathComponent("drop.jpg")
        try Self.jpeg.write(to: shot)
        composer.drop([shot.path, "/p/src/lexer.rs"])
        #expect(composer.images.last?.name == "drop.jpg")
        #expect(composer.draft == "@src/lexer.rs ")
        // Without vision a dropped image says why, and other files are mentioned as before.
        let blind = try Kit.composer(FakeHost(), Kit.state(Self.seeing(nil)))
        blind.drop([shot.path])
        #expect(blind.images.isEmpty && blind.draft.isEmpty)
        #expect(blind.statusHint == ComposerImages.noVision)
    }

    // MARK: Profiles (F5-03)

    @Test("the profile choice shows while the session has no turns, and a change goes to the app")
    func profileChoice() async throws {
        let host = FakeHost()
        host.replyHarness()
        let composer = try Kit.composer(host)
        var chosen: [String] = []
        composer.onProfile = { chosen.append($0) }
        #expect(composer.profileChoice == nil)
        await composer.loadProfiles()
        #expect(composer.profileChoice?.map(\.id) == ["code", "general", "research"])
        #expect(composer.profile == "code")
        composer.chooseProfile("code")
        composer.chooseProfile("research")
        #expect(chosen == ["research"])
        // Asked once.
        await composer.loadProfiles()
        #expect(host.params(of: "profiles.list").count == 1)
        // A session's own profile is the current one.
        composer.reset(Kit.state(Status(model: "local/granite-4.2-3b", profile: "general")))
        #expect(composer.profile == "general")
        // Once the session has turns the choice is fixed.
        let turned = try Kit.composer(
            host, Kit.state(cells: [Cell(index: 0, version: 1, kind: .user, text: "hi")]))
        await turned.loadProfiles()
        #expect(turned.profileChoice == nil)
        turned.onProfile = { chosen.append($0) }
        turned.chooseProfile("general")
        #expect(chosen == ["research"])
        #expect(
            ProfileWords.name(ProfileInfo(id: "notes", name: "", about: "", builtin: false))
                == "Notes")
    }

    // MARK: Words

    @Test("the mode menu's descriptions are on two lines at most")
    func modeLines() {
        #expect(ComposerModes.aboutLines(.ask) == "Edits and commands ask first.")
        #expect(
            ComposerModes.aboutLines(.acceptEdits)
                == "Edits inside the project run.\nCommands still ask.")
        for mode in PermissionMode.ladder {
            let lines = ComposerModes.aboutLines(mode).split(separator: "\n")
            #expect(lines.count <= 2, "\(mode)")
            #expect(lines.joined(separator: " ") == ComposerModes.about(mode))
        }
    }
}

extension CompletionTests {
    @Test("# at the start or after white space completes a handle; # with a space stays a note")
    func refTriggers() {
        func find(_ text: String) -> ComposerTrigger? {
            ComposerTrigger.find(in: text, caret: text.utf16.count)
        }
        #expect(find("#") == ComposerTrigger(kind: .refs, start: 0, end: 1, query: ""))
        #expect(find("see #6.") == ComposerTrigger(kind: .refs, start: 4, end: 7, query: "6."))
        #expect(find("# remember this") == nil)
        #expect(find("## Heading") == nil)
        #expect(find("C#") == nil)
    }

    @Test("# asks the host for turns and results; Enter inserts the handle; no match shows nothing")
    func refs() async throws {
        let host = FakeHost()
        host.reply(
            RPC.CompleteRefs.self,
            with: RefList(refs: [
                RefItem(handle: "#1.3", kind: .call, title: "bash cargo test -p parser", cell: 4),
                RefItem(handle: "#1", kind: .turn, title: "Fix the flaky parser test", cell: 0),
            ]))
        let composer = try Kit.composer(host)
        Kit.type("why did #1", into: composer)
        #expect(composer.completion?.isVisible == false)
        await composer.settle()
        let c = try #require(composer.completion)
        #expect(c.kind == .refs && c.isVisible)
        #expect(c.items.map(\.insert) == ["#1.3", "#1"])
        #expect(
            host.params(of: "complete.refs") == [
                try Kit.json(#"{"id":"s1","query":"1","limit":20}"#)
            ])
        #expect(composer.key(.enter([])) == .handled)
        #expect(composer.draft == "why did #1.3 ")

        let none = FakeHost()
        none.reply(RPC.CompleteRefs.self, with: RefList(refs: []))
        let quiet = try Kit.composer(none)
        Kit.type("#hashtag", into: quiet)
        await quiet.settle()
        #expect(quiet.completion?.isVisible == false)
    }
}

extension StatusLineTests {
    @Test("a loading model's line says the time left or the stage, as load-format.json")
    func loadWords() throws {
        let url = Fixture.directory.deletingLastPathComponent()
            .appendingPathComponent("ui/load-format.json")
        let root = try Wire.decode(JSONValue.self, from: Data(contentsOf: url))
        guard case .array(let lines)? = root["lines"] else {
            Issue.record("no lines")
            return
        }
        #expect(lines.count >= 6)
        for line in lines {
            let model = try #require(line["model"]?.stringValue)
            let stage = line["stage"]?.stringValue.flatMap(LoadStage.init(rawValue:))
            let eta = line["eta_ms"]?.intValue
            guard case .number(let elapsed)? = line["elapsed_s"] else {
                Issue.record("no elapsed_s")
                continue
            }
            let words =
                "Loading \(model)"
                + StatusFormat.loadDetail(stage: stage, etaMs: eta, elapsed: elapsed)
            #expect(words == line["text"]?.stringValue, "\(line["case"]?.stringValue ?? "")")
            // The status line says the same once the host reports a stage or a time left.
            guard stage != nil || eta != nil else { continue }
            let activity = ChatActivity.loading(
                model: model, needsMib: nil, budgetMib: nil, stage: stage, etaMs: eta)
            #expect(ChatStatusLine.of(activity, elapsed: elapsed).spoken == words)
            #expect(activity.showsClock)
        }
        // Without stages the line is as before: what the model needs.
        let old = ChatActivity.loading(model: "m", needsMib: 8090, budgetMib: 10_854)
        #expect(!old.showsClock)
        #expect(ChatStatusLine.of(old, elapsed: 3).detail.hasPrefix(" · needs "))
    }
}
