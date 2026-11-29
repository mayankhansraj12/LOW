import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

@MainActor
@Suite("Composer: placeholder and buttons, keys, history, sending")
struct ComposerTests {
    typealias Kit = DockTestKit

    // MARK: - 5.17's tables

    /// The placeholder table of 5.17, with the order in which situations win.
    @Test("the placeholder follows the table of 5.17")
    func placeholders() {
        let cases: [(ComposerSituation, String)] = [
            (ComposerSituation(newSession: true), "Ask LOW to explain, change or run something"),
            (ComposerSituation(), "Reply, or type / for commands and @ for files"),
            (ComposerSituation(running: true), "Add a message: it is sent when this turn ends"),
            (ComposerSituation(running: true, question: true), "Type your answer"),
            (
                ComposerSituation(newSession: true, planMode: true),
                "Describe what to plan. Nothing is changed in this mode."
            ),
            (
                ComposerSituation(running: true, disabled: "Set up a model to start"),
                "Set up a model to start"
            ),
        ]
        for (situation, placeholder) in cases {
            #expect(ComposerControls.of(situation).placeholder == placeholder, "\(situation)")
        }
    }

    /// The button table of 5.17: Send disabled, Send, Stop only, Stop and Send.
    @Test("the buttons follow the table of 5.17")
    func buttons() {
        func send(_ enabled: Bool, _ tooltip: String) -> ComposerSendButton {
            ComposerSendButton(enabled: enabled, name: "Send", tooltip: tooltip)
        }
        let cases: [(Bool, String, Bool, ComposerSendButton?)] = [
            (false, "", false, send(false, "Send")),
            (false, "  \n", false, send(false, "Send")),
            (false, "fix it", false, send(true, "Send")),
            (true, "", true, nil),
            (true, "and then", true, send(true, "Send when this turn ends")),
        ]
        for (running, text, stop, expected) in cases {
            let c = ComposerControls.of(ComposerSituation(running: running, text: text))
            #expect(c.stop == stop && c.send == expected, "\(running) \(text)")
            #expect(c.enabled && c.hint == nil)
        }
        let note = ComposerControls.of(ComposerSituation(text: "# run cargo fmt first"))
        #expect(note.send?.name == "Remember")
        #expect(note.hint == "Enter saves this line to LOW.md")
        let off = ComposerControls.of(
            ComposerSituation(disabled: "Set up a model to start", text: "draft"))
        #expect(!off.enabled && off.send?.enabled == false && !off.stop)
    }

    /// The situations as the session's own state gives them, from the fixtures.
    @Test("each situation follows from the session")
    func situations() async throws {
        let (host, model) = try await Kit.session("chat_tools_approval", "20261127-0931-r7c2xd")
        let composer = model.composer
        // A new session.
        #expect(composer.controls.placeholder == "Ask LOW to explain, change or run something")
        #expect(
            composer.controls.send
                == ComposerSendButton(enabled: false, name: "Send", tooltip: "Send"))
        #expect(!composer.controls.stop)
        // A turn runs, waiting for an approval.
        try await composer.send(
            "The test number_accepts_leading_zeros fails in @src/parse.rs. Fix it.")
        await host.settle()
        #expect(composer.busy)
        #expect(composer.controls.placeholder == "Add a message: it is sent when this turn ends")
        #expect(composer.controls.stop && composer.controls.send == nil)
        // Allowed, the model goes on and asks a question.
        try await model.approvals.decide(1, .allowOnce)
        await host.settle()
        #expect(
            composer.question?.question == "Run the whole test suite, or only the parser tests?")
        #expect(composer.controls.placeholder == "Type your answer")

        let running = try Kit.composer(
            FakeHost(), Kit.state(Status(busy: true, phase: .writing, model: "local/m")))
        #expect(running.controls.placeholder == "Add a message: it is sent when this turn ends")
        #expect(running.controls.stop && running.controls.send == nil)
        Kit.type("and then", into: running)
        #expect(running.controls.send?.tooltip == "Send when this turn ends")

        // After the first turn; then Plan mode.
        let (chatHost, chat) = try await Kit.session("composer", "20261127-0915-k3f9aq")
        #expect(
            chat.composer.controls.placeholder == "Reply, or type / for commands and @ for files")
        try await chat.composer.send("/plan")
        await chatHost.settle()
        #expect(chat.composer.mode == .plan)
        #expect(
            chat.composer.controls.placeholder
                == "Describe what to plan. Nothing is changed in this mode.")
        // Disabled, with its reason.
        chat.composer.unavailable = "Set up a model to start"
        #expect(chat.composer.controls.placeholder == "Set up a model to start")
        #expect(!chat.composer.controls.enabled)
    }

    // MARK: - Keys

    @Test("Enter sends the draft and clears it; Shift, Alt and Ctrl+J add a line")
    func enter() async throws {
        let host = FakeHost()
        host.reply(RPC.SessionSend.self, with: SendResult(action: .sent))
        let composer = try Kit.composer(host)
        Kit.type("fix the parser", into: composer)
        let revision = composer.revision
        #expect(composer.key(.enter([])) == .handled)
        await composer.settle()
        #expect(
            host.params(of: "session.send") == [
                try Kit.json(#"{"id":"s1","text":"fix the parser"}"#)
            ])
        #expect(composer.draft.isEmpty && composer.caret == 0)
        #expect(composer.revision > revision)

        Kit.type("two", into: composer)
        #expect(composer.key(.enter(.shift)) == .newline)
        #expect(composer.key(.enter(.option)) == .newline)
        #expect(composer.key(.lineFeed) == .newline)
        #expect(composer.key(.enter(.control)) == .newline)
        await composer.settle()
        #expect(host.params(of: "session.send").count == 1)
        // Nothing to send: Enter does nothing.
        Kit.type("   ", into: composer)
        #expect(composer.key(.enter([])) == .handled)
        await composer.settle()
        #expect(host.params(of: "session.send").count == 1)
    }

    @Test("with Send with Mod+Enter, Enter adds a line and Mod+Enter sends")
    func modEnter() async throws {
        let host = FakeHost()
        host.reply(RPC.SessionSend.self, with: SendResult(action: .sent))
        let composer = try Kit.composer(host)
        composer.sendKey = .modEnter
        Kit.type("first line", into: composer)
        #expect(composer.key(.enter([])) == .newline)
        #expect(composer.key(.enter(.command)) == .handled)
        await composer.settle()
        #expect(host.params(of: "session.send").map { $0["text"] } == ["first line"])
    }

    @Test("Up in an empty box brings back this project's messages; Up and Down walk them")
    func history() async throws {
        let host = FakeHost()
        host.reply(RPC.SessionSend.self, with: SendResult(action: .sent))
        let env = AppEnvironment.testing(hello: try Kit.hello())
        let composer = try Kit.composer(host, env: env)
        // Nothing to bring back yet: Up is the text view's.
        #expect(composer.key(.up) == .ignored)
        for text in ["first", "second", "third\nwith two lines"] {
            Kit.type(text, into: composer)
            try await composer.send()
        }
        #expect(composer.historyEntries == ["first", "second", "third\nwith two lines"])
        #expect(composer.key(.up) == .handled)
        #expect(composer.draft == "third\nwith two lines")
        #expect(composer.caret == composer.draft.utf16.count)
        // The caret is on the last of two lines: Up moves it first.
        #expect(composer.key(.up, ComposerKeyContext(caretOnFirstLine: false)) == .ignored)
        #expect(composer.key(.up, ComposerKeyContext(caretOnFirstLine: true)) == .handled)
        #expect(composer.draft == "second")
        #expect(composer.key(.up) == .handled)
        #expect(composer.draft == "first")
        // At the oldest, Up stays.
        #expect(composer.key(.up) == .handled)
        #expect(composer.draft == "first")
        #expect(composer.key(.down) == .handled)
        #expect(composer.draft == "second")
        #expect(composer.key(.down) == .handled)
        #expect(composer.key(.down) == .handled)
        #expect(composer.draft.isEmpty)
        #expect(composer.key(.down) == .ignored)
        // Editing a recalled message ends the walk: Up and Down are the caret's again.
        #expect(composer.key(.up) == .handled)
        Kit.type("third\nwith two lines, edited", into: composer)
        #expect(composer.key(.up) == .ignored)
        #expect(composer.key(.down) == .ignored)

        // The history is the project's, kept across composers, at most 50.
        let again = try Kit.composer(FakeHost(), env: env)
        #expect(again.historyEntries.count == 3)
        #expect(again.key(.up) == .handled)
        #expect(again.draft == "third\nwith two lines")
        let elsewhere = try Kit.composer(FakeHost(), Kit.state(cwd: "/other"), env: env)
        #expect(elsewhere.key(.up) == .ignored)
        for i in 0..<60 {
            Kit.type("message \(i)", into: composer)
            try await composer.send()
        }
        #expect(composer.historyEntries.count == ComposerModel.historyLimit)
        #expect(composer.historyEntries.last == "message 59")
    }

    @Test("Tab accepts a completion, else moves focus on; Shift+Tab cycles the mode")
    func tabs() async throws {
        let host = FakeHost()
        host.reply(RPC.SessionOp.self, with: Empty())
        let composer = try Kit.composer(host)
        #expect(composer.key(.tab) == .focusNext)
        Kit.type("/he", into: composer)
        #expect(composer.key(.tab) == .handled)
        #expect(composer.draft == "/help ")
        #expect(composer.completion == nil)

        // Ask, Accept edits, Plan, Ask; with Auto allowed, Plan, Auto, Ask.
        for _ in 0..<3 { #expect(composer.key(.backtab) == .handled) }
        await composer.settle()
        let modes = Kit.ops(host).map { $0["data"]?["mode"] }
        #expect(modes == ["accept-edits", "plan", "ask"])
        #expect(
            Kit.ops(host).first
                == (try Kit.json(#"{"type":"set_mode","data":{"mode":"accept-edits"}}"#)))
        #expect(ComposerModes.next(after: .plan, autoAllowed: true) == .auto)
        #expect(ComposerModes.next(after: .auto, autoAllowed: true) == .ask)
        #expect(ComposerModes.choices(autoAllowed: false) == [.plan, .ask, .acceptEdits])
        // The session's own modes win, in ladder order, Allow everything last (3.1.3).
        #expect(
            ComposerModes.choices(autoAllowed: false, offered: [.allowAll, .ask, .plan])
                == [.plan, .ask, .allowAll])
        // Never in the Shift+Tab cycle.
        #expect(ComposerModes.next(after: .allowAll, autoAllowed: true) == .ask)
        #expect(ComposerModes.next(after: .auto, autoAllowed: true) != .allowAll)
        // Neutral chips with a state dot (5.17).
        #expect(ComposerModes.dot(.plan) == .accent && ComposerModes.dot(.ask) == nil)
        #expect(ComposerModes.dot(.acceptEdits) == .hollowWarning)
        #expect(ComposerModes.dot(.auto) == .warning && ComposerModes.dot(.allowAll) == .warning)
    }

    @Test("Esc closes the popup, else stops a turn from an empty box, and never clears text")
    func escape() async throws {
        let host = FakeHost()
        host.reply(RPC.SessionOp.self, with: Empty())
        let composer = try Kit.composer(
            host, Kit.state(Status(busy: true, phase: .thinking, model: "local/m")))
        Kit.type("/co", into: composer)
        #expect(composer.completion != nil)
        #expect(composer.key(.escape) == .handled)
        #expect(composer.completion == nil && composer.draft == "/co")
        // Text in the box: Esc does nothing more.
        #expect(composer.key(.escape) == .handled)
        await composer.settle()
        #expect(Kit.ops(host).isEmpty)
        #expect(composer.draft == "/co")
        // An empty box while a turn runs: Esc stops it.
        Kit.type("", into: composer)
        #expect(composer.key(.escape) == .handled)
        await composer.settle()
        #expect(Kit.ops(host) == [try Kit.json(#"{"type":"interrupt"}"#)])
        // Idle: nothing to stop.
        let idle = try Kit.composer(host)
        #expect(idle.key(.escape) == .handled)
        await idle.settle()
        #expect(Kit.ops(host).count == 1)
    }

    // MARK: - Sending

    @Test("a message sent during a turn is queued until it appears in the transcript")
    func queued() async throws {
        let host = FakeHost()
        host.reply(RPC.SessionSend.self, with: SendResult(action: .sent))
        let busy = Status(busy: true, phase: .writing, model: "local/m")
        let composer = try Kit.composer(host, Kit.state(busy))
        Kit.type("and then run the tests\nall of them", into: composer)
        try await composer.send()
        #expect(composer.queued.map(\.text) == ["and then run the tests\nall of them"])
        #expect(composer.queued.first?.firstLine == "and then run the tests")
        // Commands run by the engine are not messages that wait.
        Kit.type("/compact", into: composer)
        try await composer.send()
        Kit.type("second", into: composer)
        try await composer.send()
        #expect(composer.queued.map(\.text) == ["and then run the tests\nall of them", "second"])
        // The engine takes the first: its user cell arrives (with a file after it).
        composer.apply(
            Kit.update(
                1,
                cells: [
                    .put(
                        Cell(
                            index: 0, version: 1, kind: .user,
                            text: "and then run the tests\nall of them\n\n<file path=\"a\">…</file>"
                        ))
                ]))
        #expect(composer.queued.map(\.text) == ["second"])
        // Three rows at most, then "n more queued".
        let rows = (1...5).map { ComposerQueuedRow(id: $0, text: "m\($0)") }
        let shown = ComposerQueuedRow.shown(rows)
        #expect(shown.rows.map(\.id) == [1, 2, 3] && shown.more == 2)
        // A message sent while idle is not queued.
        let idle = try Kit.composer(host)
        Kit.type("hello", into: idle)
        try await idle.send()
        #expect(idle.queued.isEmpty)
    }

    @Test("when the host sends its queue, the rows are the host's")
    func hostQueue() async throws {
        let host = FakeHost()
        host.reply(RPC.SessionSend.self, with: SendResult(action: .sent))
        var state = Kit.state(Status(busy: true, phase: .writing, model: "local/m"))
        state.queued = [QueuedMessage(id: 7, text: "and then run the tests")]
        let composer = try Kit.composer(host, state)
        #expect(composer.queued == [ComposerQueuedRow(id: 7, text: "and then run the tests")])
        // What the composer sends is listed when the host says so, not before.
        Kit.type("second", into: composer)
        try await composer.send()
        #expect(composer.queued.map(\.id) == [7])
        composer.apply(
            SessionUpdate(
                id: Kit.id, seq: 1,
                queued: [
                    QueuedMessage(id: 7, text: "and then run the tests"),
                    QueuedMessage(id: 8, text: "second"),
                ]))
        #expect(composer.queued.map(\.id) == [7, 8])
        // A user cell does not take a row away; the host's next list does.
        composer.apply(
            SessionUpdate(
                id: Kit.id, seq: 2,
                cells: [
                    .put(Cell(index: 0, version: 1, kind: .user, text: "and then run the tests"))
                ]))
        #expect(composer.queued.map(\.id) == [7, 8])
        composer.apply(
            SessionUpdate(id: Kit.id, seq: 3, queued: [QueuedMessage(id: 8, text: "second")]))
        #expect(composer.queued.map(\.id) == [8])
    }

    @Test("a question takes the composer's text, or a digit, as its answer")
    func answers() async throws {
        let host = FakeHost()
        host.reply(RPC.SessionOp.self, with: Empty())
        let ask = PendingView.ask(
            PendingView.Ask(
                id: 2, question: "Run the whole test suite, or only the parser tests?",
                options: ["All tests", "Only parser tests"]))
        let waiting = Status(busy: true, phase: .waiting, model: "local/m")
        let composer = try Kit.composer(host, Kit.state(waiting, pending: [ask]))
        #expect(composer.controls.placeholder == "Type your answer")
        #expect(composer.key(.character("2")) == .handled)
        await composer.settle()
        #expect(
            Kit.ops(host).last
                == (try Kit.json(
                    #"{"type":"ask_answer","data":{"request":2,"answer":"Only parser tests"}}"#)))
        // A digit beyond the options, or with text in the box, is typing.
        #expect(composer.key(.character("3")) == .ignored)
        Kit.type("All of them, please", into: composer)
        #expect(composer.key(.character("1")) == .ignored)
        #expect(composer.key(.enter([])) == .handled)
        await composer.settle()
        #expect(
            Kit.ops(host).last
                == (try Kit.json(
                    #"{"type":"ask_answer","data":{"request":2,"answer":"All of them, please"}}"#)))
        #expect(composer.draft.isEmpty)
        #expect(host.params(of: "session.send").isEmpty)
    }

    @Test("what session.send hands back is carried out")
    func actions() async throws {
        let env = AppEnvironment.testing(hello: try Kit.hello())
        let (host, model) = try await Kit.session("composer", "20261127-0915-k3f9aq", env: env)
        let composer = model.composer
        var intents: [ComposerIntent] = []
        composer.onIntent = { intents.append($0) }
        host.reply(RPC.PrefsSet.self, with: Empty())
        for text in ["/help", "/theme", "/thinking", "/rewind 2", "/tui", "/quit"] {
            Kit.type(text, into: composer)
            try await composer.send()
            #expect(composer.draft.isEmpty, "\(text)")
        }
        // A note is shown, and the draft stays so it can be fixed.
        Kit.type("/frob", into: composer)
        try await composer.send()
        #expect(composer.draft == "/frob")
        #expect(
            intents == [
                .help, .pickTheme, .toggleThinking, .rewind(turns: 2), .switchView, .quit,
                .note("unknown command /frob (type /help)"),
            ])
        // Reasoning is shown now, and the terminal program will show it too.
        #expect(env.info.showThinking)
        #expect(host.params(of: "prefs.set") == [try Kit.json(#"{"show_thinking":true}"#)])
    }

    @Test("/theme with a name switches the theme and remembers it")
    func theme() async throws {
        let host = FakeHost()
        host.reply(RPC.SessionSend.self, with: SendResult(action: .theme, arg: "low-light"))
        var light = Theme.lowDark
        light.name = "low-light"
        light.dark = false
        host.reply(RPC.ThemesGet.self, with: light)
        host.reply(RPC.PrefsSet.self, with: Empty())
        let env = AppEnvironment.testing(hello: try Kit.hello())
        let composer = try Kit.composer(host, env: env)
        Kit.type("/theme low-light", into: composer)
        try await composer.send()
        #expect(env.info.theme.name == "low-light")
        #expect(host.params(of: "themes.get") == [try Kit.json(#"{"name":"low-light"}"#)])
        #expect(host.params(of: "prefs.set") == [try Kit.json(#"{"theme":"low-light"}"#)])
    }

    @Test("the pickers send the engine's ops")
    func pickers() async throws {
        let (host, model) = try await Kit.session("composer", "20261127-0915-k3f9aq")
        let composer = model.composer
        // The fixture's order: /plan first, then the pickers.
        try await composer.send("/plan")
        await host.settle()
        #expect(composer.mode == .plan)
        composer.setMode(.acceptEdits)
        #expect(composer.mode == .acceptEdits)
        await composer.settle()
        await host.settle()
        composer.setReasoning(.high)
        await composer.settle()
        await host.settle()
        #expect(composer.reasoning == .high)
        composer.setReasoning(nil)
        await composer.settle()
        await host.settle()
        #expect(composer.reasoning == nil)
        // Exactly the ops the fixture records.
        #expect(
            Kit.ops(host) == [
                try Kit.json(#"{"type":"set_mode","data":{"mode":"accept-edits"}}"#),
                try Kit.json(#"{"type":"set_reasoning","data":{"level":"high"}}"#),
                try Kit.json(#"{"type":"set_reasoning","data":{"level":null}}"#),
            ])
        #expect(ComposerEfforts.label(.xhigh) == "Effort: extra high")
        #expect(ComposerEfforts.label(nil) == "Effort: default")
        #expect(
            ComposerEfforts.choices.map(ComposerEfforts.name) == [
                "Default", "Off", "Low", "Medium", "High", "Extra high", "Max",
            ])
        // The price of a change: a local model reads the conversation again.
        #expect(composer.place == .computer)
        #expect(composer.effortPrice == "The model re-reads the conversation: about 5 s")
        #expect(
            ComposerEfforts.price(place: .cloud, rereadSecs: 150)
                == "The provider's cache is rebuilt on the next request")
        #expect(
            ComposerEfforts.price(place: .computer, rereadSecs: 150)
                == "The model re-reads the conversation: about 2.5 min")
        // Another model: the session moves to it.
        var intents: [ComposerIntent] = []
        composer.onIntent = { intents.append($0) }
        composer.chooseModel("anthropic/claude-sonnet-5")
        composer.chooseModel("local/granite-4.2-3b")
        #expect(intents == [.chooseModel("anthropic/claude-sonnet-5")])
    }

    @Test("the add menu types its character; dropped files become mentions")
    func insertAndMention() async throws {
        let composer = try Kit.composer()
        composer.insert(.note)
        #expect(composer.draft == "# ")
        Kit.type("# keep error messages short", into: composer)
        #expect(composer.controls.send?.name == "Remember")
        #expect(composer.statusHint == "Enter saves this line to LOW.md")

        let empty = try Kit.composer()
        empty.insert(.command)
        #expect(empty.draft == "/" && empty.completion?.kind == .commands)

        let files = try Kit.composer()
        Kit.type("look at", into: files)
        files.insert(.file)
        #expect(files.draft == "look at @")
        #expect(files.completion?.kind == .files)

        let dropped = try Kit.composer()
        Kit.type("compare", into: dropped)
        let left = dropped.mention(["/p/src/a.rs", "/elsewhere/b.rs"])
        #expect(left == 0)
        #expect(dropped.draft == "compare @src/a.rs @/elsewhere/b.rs ")
        #expect(dropped.mention((0..<12).map { "/p/f\($0)" }) == 2)
        dropped.dropCount = 2
        #expect(dropped.statusHint == "Drop to mention 2 files")
    }

    @Test("the plan strip shows the step in progress and how far the plan is")
    func planStrip() {
        let todos = [
            Todo(text: "Find the bug", status: .done), Todo(text: "Fix it", status: .inProgress),
            Todo(text: "Run the tests", status: .pending),
        ]
        let strip = ComposerPlanStrip.of(todos)
        #expect(strip?.text == "Fix it" && strip?.status == .inProgress)
        #expect(strip?.progress == "Plan · 1 of 3")
        let next = ComposerPlanStrip.of([todos[0], Todo(text: "Ship", status: .pending)])
        #expect(next?.text == "Ship" && next?.status == .pending)
        let done = ComposerPlanStrip.of(todos.map { Todo(text: $0.text, status: .done) })
        #expect(done?.text == "All 3 steps done" && done?.status == .done)
        #expect(ComposerPlanStrip.of([]) == nil)
    }

    @Test("the reading line follows a local model reading the prompt")
    func readingLine() throws {
        var reading = ReadProgressInfo()
        reading.processed = 64
        reading.total = 152
        let status = Status(busy: true, phase: .reading, reading: reading, model: "local/m")
        let composer = try Kit.composer(FakeHost(), Kit.state(status))
        #expect(composer.reading?.processed == 64)
        let writing = try Kit.composer(
            FakeHost(), Kit.state(Status(busy: true, phase: .writing, model: "local/m")))
        #expect(writing.reading == nil)
    }
}
