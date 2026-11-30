import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The general harness in the composer (plan-finish F5): Send now, attached files, the profile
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

    // MARK: Attached files (plan-attachments 7.3 to 7.7)

    /// A PDF that waits for a choice, as the attach screen's plan has it.
    static let longPlan = FilePlan(
        sent: .native, tokens: 310_000, bytes: 9_400_000, facts: "PDF · 212 pages · ≈ 310K tok",
        level: .warn, note: "report.pdf is about 310K tokens; this chat has room for 182K.",
        short: "too long for this chat",
        offers: [
            Offer(
                id: .pages, label: "Send pages 1–58",
                send: FileSend(
                    blob: FakeHost.demoFiles[0].blob, form: .native,
                    part: FilePart(pages: 1...58))),
            Offer(
                id: .text, label: "Send as text (96K tok)",
                send: FileSend(blob: FakeHost.demoFiles[0].blob, form: .text)),
            Offer(id: .remove, label: "Remove"),
        ])

    @Test("files are staged and planned: each tile's line, the total, and Send held by a choice")
    func stageAndPlan() async throws {
        let host = FakeHost()
        host.replyAttach(plans: [FakeHost.demoFiles[0].blob: Self.longPlan])
        let composer = try Kit.composer(host, Kit.state(Self.seeing(true)))
        Kit.type("compare", into: composer)
        #expect(composer.attach([URL(fileURLWithPath: "/d/report.pdf")]) == 1)
        // The tile is there at once, before the host answered.
        #expect(composer.files.map(\.name) == ["report.pdf"])
        #expect(composer.files[0].state == .quiet && composer.files[0].kind == .pdf)
        #expect(composer.statusHint == "Reading report.pdf…")
        #expect(composer.controls.send?.enabled == false)
        #expect(composer.controls.send?.tooltip == "Waiting for report.pdf")
        await composer.settle()
        let file = try #require(composer.files.first)
        #expect(file.state == .choice && file.line == "too long for this chat")
        #expect(composer.statusHint == "Choose how to send report.pdf")
        #expect(composer.statusAlerts)
        #expect(!composer.canSend)
        #expect(composer.controls.send?.tooltip == "Choose how to send report.pdf")
        let row = try #require(composer.choiceRows.first)
        #expect(row.sentence == Self.longPlan.note && !row.blocked)
        #expect(
            row.offers.map { ComposerFiles.spoken($0.label) } == [
                "Send pages 1 to 58", "Send as text", "Remove",
            ])
        // A choice goes to the host as the offer says, and the tray is planned again.
        host.on(RPC.AttachPlan.self) { params in
            let plans = params.files.map { send in
                FilePlan(
                    sent: send.form == .text ? .text : .native, tokens: 96_000, bytes: 380_000,
                    facts: "PDF · 212 pages · as text · ≈ 96K tok")
            }
            return AttachPlanned(
                plans: plans,
                total: FileTotal(
                    files: plans.count, tokens: 96_000, bytes: 380_000,
                    line: "1 file · ≈ 96K tokens · about $0.29 to read once", fits: true))
        }
        composer.choose(row.offers[1], for: row.file)
        await composer.settle()
        #expect(composer.files[0].send?.form == .text)
        #expect(composer.files[0].state == .ready)
        #expect(composer.files[0].line == "PDF · 212 pages · as text · ≈ 96K tok")
        #expect(composer.statusHint == "1 file · ≈ 96K tokens · about $0.29 to read once")
        #expect(!composer.statusAlerts)
        #expect(composer.pendingTokens == 96_000)
        #expect(composer.trayValue == "1 file, about 96K tokens")
        #expect(composer.canSend)
        let planned = host.params(of: "attach.plan").last?["files"]
        #expect(
            planned
                == (try Kit.json(
                    #"[{"blob":"\#(FakeHost.demoFiles[0].blob)","name":"report.pdf","form":"text"}]"#
                )))
        // Remove: the tray is empty and its total goes.
        composer.removeFile(row.file)
        #expect(
            composer.files.isEmpty && composer.fileTotal == nil && composer.pendingTokens == nil)
        #expect(composer.statusHint == nil)
    }

    @Test("a file the host refuses leaves the tray, and the status line says why")
    func refused() async throws {
        let host = FakeHost()
        host.replyAttach()
        let composer = try Kit.composer(host, Kit.state(Self.seeing(true)))
        var toasts: [String] = []
        composer.onToast = { toasts.append($0) }
        composer.attach([
            URL(fileURLWithPath: "/d/clip.mp4"), URL(fileURLWithPath: "/d/report.pdf"),
            URL(fileURLWithPath: "/d/movie.mov"),
        ])
        await composer.settle()
        #expect(composer.files.map(\.name) == ["report.pdf"])
        #expect(composer.statusHint == "movie.mov is a video. LOW does not read audio or video.")
        #expect(composer.statusAlerts)
        #expect(toasts == ["2 files were left out"])
        // Typing clears the reason; the total comes back.
        Kit.type("look", into: composer)
        #expect(composer.statusHint == "1 file")
        // A message takes ten; a toast says how many were left out.
        composer.attach((1...12).map { URL(fileURLWithPath: "/d/f\($0).png") })
        await composer.settle()
        #expect(composer.files.count == ComposerFiles.limit)
        #expect(toasts.last == "A message takes at most 10 files; 3 were left out.")
    }

    @Test("a message goes with its files, and may be files alone")
    func sendFiles() async throws {
        let host = FakeHost()
        host.replyAttach()
        host.reply(RPC.SessionSend.self, with: SendResult(action: .sent))
        let composer = try Kit.composer(host, Kit.state(Self.seeing(true)))
        #expect(!composer.canSend)
        composer.attach([URL(fileURLWithPath: "/d/shot.png")])
        await composer.settle()
        // Files alone are a message.
        #expect(composer.canSend)
        try await composer.send()
        let blob = FakeHost.demoFiles[0].blob
        #expect(
            host.params(of: "session.send")
                == [
                    try Kit.json(
                        #"{"id":"s1","text":"","files":[{"blob":"\#(blob)","name":"shot.png","form":"auto"}]}"#
                    )
                ])
        #expect(composer.files.isEmpty && composer.fileTotal == nil)
        // Without files the params are as before.
        Kit.type("thanks", into: composer)
        try await composer.send()
        #expect(
            host.params(of: "session.send").last == (try Kit.json(#"{"id":"s1","text":"thanks"}"#)))
    }

    @Test("a pasted image or long text is written to the paste folder and staged as temporary")
    func paste() async throws {
        let dir = try Self.folder("paste")
        let host = FakeHost()
        host.replyAttach()
        let composer = try Kit.composer(host, Kit.state(Self.seeing(nil)))
        composer.pasteFolder = dir.appendingPathComponent("paste")
        // Offered with every model: the plan says what happens.
        #expect(composer.paste(image: Self.png))
        #expect(!composer.paste(image: Data("text".utf8)))
        let long = (1...80).map { "line \($0)" }.joined(separator: "\n")
        #expect(ComposerFiles.pastesAsFile(long) && !ComposerFiles.pastesAsFile("short"))
        #expect(composer.paste(longText: long))
        await composer.settle()
        #expect(composer.files.map(\.name) == ["Pasted image", "Pasted text"])
        #expect(composer.files.allSatisfy { $0.origin == nil })
        let staged: [JSONValue] = host.params(of: "attach.stage").compactMap {
            if case .array(let files)? = $0["files"] { return files.first }
            return nil
        }
        // The environment's clock is fixed at 1970-01-01 00:00:00 UTC.
        // Each paste stages on its own; they may reach the host in either order.
        #expect(Set(staged.map { $0["name"]?.stringValue }) == ["Pasted image", "Pasted text"])
        #expect(staged.map { $0["temp"]?.boolValue } == [true, true])
        #expect(
            Set(
                staged.map {
                    URL(fileURLWithPath: $0["path"]?.stringValue ?? "").lastPathComponent
                }) == ["paste-19700101-000000.png", "paste-19700101-000000.txt"])
        #expect(composer.announcement?.hasPrefix("Attached Pasted") == true)
        // "Insert as text instead".
        composer.insertInstead(composer.files[1].id)
        #expect(composer.files.map(\.name) == ["Pasted image"])
        #expect(composer.draft == long)
    }

    @Test("a drop attaches files, mentions text inside the project and folders")
    func dropRoutes() async throws {
        let host = FakeHost()
        host.replyAttach()
        let composer = try Kit.composer(host, Kit.state(Self.seeing(true)))
        composer.dragging(["/d/shot.png", "/p/src/lexer.rs", "/p/docs/", "/d/notes.md"])
        #expect(composer.dropping == ComposerDrop(attach: 2, mentionFiles: 1, mentionFolders: 1))
        #expect(composer.statusHint == "Drop to attach 2 files and mention 2")
        composer.drop(["/d/shot.png", "/p/src/lexer.rs", "/p/docs/", "/d/notes.md"])
        await composer.settle()
        #expect(composer.dropping == nil)
        #expect(composer.files.map(\.name) == ["shot.png", "notes.md"])
        #expect(composer.draft == "@src/lexer.rs @docs/ ")
        // A PDF inside the project is attached too.
        #expect(ComposerFiles.route("/p/report.pdf", project: "/p") == .attach)
    }

    @Test("a tile's state and line follow its reading, its plan and its choice")
    func tileStates() {
        var file = TrayFile(id: 1, name: "huge.pdf")
        #expect(file.state == .quiet && file.line == "" && file.holds)
        file.slow = true
        #expect(file.state == .reading(nil) && file.line == "Reading…")
        file.progress = AttachProgress(token: 1, phase: .reading, done: 37, total: 120)
        #expect(file.line == "Reading page 37 of 120")
        if case .reading(let share?) = file.state {
            #expect(abs(share - 37.0 / 120) < 0.001)
        } else {
            Issue.record("not reading")
        }
        file.staged = FakeHost.demoFiles[0]
        file.plan = FilePlan(
            sent: .leftOut, tokens: 0, bytes: 0, facts: "1456 × 819", level: .error,
            note: "bonsai-2.5-27b does not read images.", short: "this model does not read images",
            offers: [
                Offer(id: .model, label: "Choose another model"),
                Offer(id: .remove, label: "Remove"),
            ])
        #expect(file.state == .refused && file.line == "this model does not read images")
        #expect(file.choice?.blocked == true)
        #expect(file.tooltip == "bonsai-2.5-27b does not read images.")
    }

    @Test("the words of attached files")
    func fileWords() {
        #expect(ComposerDrop(attach: 1).words == "Drop to attach 1 file")
        #expect(ComposerDrop(mentionFolders: 1).words == "Drop to mention 1 folder")
        #expect(
            ComposerDrop(mentionFiles: 1, mentionFolders: 2).words
                == "Drop to mention 1 file and 2 folders")
        #expect(ComposerDrop().words == "Drop to add files")
        #expect(ComposerFiles.tooMany(1) == "A message takes at most 10 files; 1 was left out.")
        #expect(ComposerFiles.spoken("Send pages 3–5 as images") == "Send pages 3 to 5 as images")
        #expect(ComposerFiles.spoken("Send it smaller (1024 px)") == "Send it smaller")
        #expect(ComposerFiles.moreChoices(2) == "2 more files need a choice")
        #expect(ComposerFiles.groupValue(files: 3, tokens: 45_000) == "3 files, about 45K tokens")
        let files: [(name: String, kind: AttachKind)] = [
            ("shot.png", .image), ("chart.png", .image), ("report.pdf", .pdf),
        ]
        let native = FilePlan(sent: .native, tokens: 1, bytes: 1, facts: "")
        let text = FilePlan(sent: .text, tokens: 1, bytes: 1, facts: "")
        let none = FilePlan(sent: .leftOut, tokens: 0, bytes: 0, facts: "")
        #expect(
            ComposerFiles.pickerLine(
                model: "local/bonsai-2.5-27b", current: "anthropic/claude-opus-5-5", files: files,
                plans: [none, none, text], now: nil) == "Can't read 2 images in this chat")
        #expect(
            ComposerFiles.pickerLine(
                model: "openai/gpt-5.2", current: "anthropic/claude-opus-5-5", files: files,
                plans: [native, native, native], now: nil)
                == "Sends this chat's 3 files to OpenAI")
        #expect(
            ComposerFiles.pickerLine(
                model: "anthropic/claude-haiku-5", current: "anthropic/claude-opus-5-5",
                files: files, plans: [native, native, text], now: [native, native, native])
                == "Reads report.pdf as text")
        #expect(
            ComposerFiles.pickerLine(
                model: "anthropic/claude-opus-5-5", current: "anthropic/claude-opus-5-5",
                files: files, plans: [], now: nil) == nil)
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
