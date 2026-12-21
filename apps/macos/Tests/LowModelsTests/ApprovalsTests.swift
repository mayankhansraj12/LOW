import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

@MainActor
@Suite("Approval, plan and question cards: every button and key sends the exact Op")
struct ApprovalsTests {
    typealias Kit = DockTestKit

    static let edit = PendingView.approval(
        PendingView.Approval(
            id: 1, title: "edit src/parse.rs", kind: .edit, previewKind: .diff,
            preview: [
                DiffLine(.hunk, "@@ -41,7 +41,5 @@"), DiffLine(.del, "    if x {", o: 43),
                DiffLine(.add, "    // ok", n: 43),
            ], suggestedRule: "edit(src/**)"))
    static let push = PendingView.approval(
        PendingView.Approval(
            id: 4, title: "bash git push --force", kind: .execute, previewKind: .command,
            preview: [DiffLine(.ctx, "git push --force")], risk: ["force-pushes git history"]))
    static let plan = PendingView.approval(
        PendingView.Approval(
            id: 5, title: "plan", kind: .meta, previewKind: .text,
            preview: [DiffLine(.ctx, "1. Read the parser"), DiffLine(.ctx, "2. Fix it")]))
    static let ask = PendingView.ask(
        PendingView.Ask(
            id: 2, question: "Which tests?", options: ["All tests", "Only parser tests"]))

    private func approvals(_ pending: [PendingView]) -> (FakeHost, ApprovalsModel) {
        let host = FakeHost()
        host.reply(RPC.SessionOp.self, with: Empty())
        let model = ApprovalsModel(session: Kit.id, client: host, env: .testing())
        model.reset(
            Kit.state(Status(busy: true, phase: .waiting, model: "local/m"), pending: pending))
        return (host, model)
    }

    /// Perform an action on a fresh card and return the op it sent.
    private func op(_ action: ApprovalAction, on card: PendingView) async -> JSONValue? {
        let (host, model) = approvals([card])
        model.perform(action)
        await model.settle()
        return Kit.ops(host).last
    }

    @Test("each button sends the engine's Op, as the protocol writes it")
    func buttons() async throws {
        let cases: [(ApprovalAction, PendingView, String)] = [
            (
                .allowOnce, Self.edit,
                #"{"type":"approval","data":{"request":1,"decision":{"type":"allow_once"}}}"#
            ),
            (
                .allowSession, Self.edit,
                #"{"type":"approval","data":{"request":1,"decision":{"type":"allow_session"}}}"#
            ),
            (
                .allowProject, Self.edit,
                #"{"type":"approval","data":{"request":1,"decision":{"type":"allow_project"}}}"#
            ),
            (
                .deny(feedback: nil), Self.push,
                #"{"type":"approval","data":{"request":4,"decision":{"type":"deny","data":{}}}}"#
            ),
            (
                .deny(feedback: "Don't commit; I'll review the change first."), Self.push,
                #"{"type":"approval","data":{"request":4,"decision":{"type":"deny","data":{"feedback":"Don't commit; I'll review the change first."}}}}"#
            ),
            (.stop, Self.edit, #"{"type":"interrupt"}"#),
            (
                .option(1), Self.ask,
                #"{"type":"ask_answer","data":{"request":2,"answer":"All tests"}}"#
            ),
            (
                .option(2), Self.ask,
                #"{"type":"ask_answer","data":{"request":2,"answer":"Only parser tests"}}"#
            ),
            (.stop, Self.ask, #"{"type":"interrupt"}"#),
        ]
        for (action, card, expected) in cases {
            #expect(await op(action, on: card) == (try Kit.json(expected)), "\(action)")
        }
        // The deny form: the note typed goes with the denial; an empty one is left out.
        let (host, model) = approvals([Self.push])
        model.openDenyForm()
        #expect(model.denyFormOpen)
        model.denyNote = "  Don't commit; I'll review the change first.  "
        model.submitDeny()
        await model.settle()
        #expect(
            Kit.ops(host)
                == [
                    try Kit.json(
                        #"{"type":"approval","data":{"request":4,"decision":{"type":"deny","data":{"feedback":"Don't commit; I'll review the change first."}}}}"#
                    )
                ])
        let (blankHost, blank) = approvals([Self.push])
        blank.openDenyForm()
        blank.denyNote = "   "
        blank.submitDeny()
        await blank.settle()
        #expect(
            Kit.ops(blankHost)
                == [
                    try Kit.json(
                        #"{"type":"approval","data":{"request":4,"decision":{"type":"deny","data":{}}}}"#
                    )
                ])
    }

    @Test("scopes in words: the default for this session, the menu of what is offered (5.21)")
    func scopes() {
        func approval(
            _ title: String, scopes: [ApprovalScope], rules: [String] = [], why: String? = nil
        ) -> PendingView.Approval {
            PendingView.Approval(
                id: 3, title: title, kind: .execute, previewKind: .command,
                suggestedRule: rules.first, scopes: scopes, rules: rules, why: why)
        }
        let bash = ApprovalScopes(
            approval(
                "bash cargo test", scopes: [.once, .rule, .tool, .project],
                rules: ["bash(cargo test*)"]))
        #expect(bash.button == ("Allow ", "cargo test", " for this session"))
        #expect(bash.sessionDefault == .allowSession)
        #expect(
            bash.menu.map(\.label) == [
                "This pattern: bash(cargo test*)", "Every bash command, this session",
                "This pattern, for this project · saved to .low/settings.toml",
            ])
        #expect(bash.menu.map(\.action) == [.allowSession, .allowTool, .allowProject])

        let edit = ApprovalScopes(
            approval("edit src/a/b.rs", scopes: [.once, .rule, .tool], rules: ["edit(src/a/*)"]))
        #expect(edit.button == ("Allow edits in ", "src/a/", " for this session"))
        #expect(edit.menu.map(\.label).last == "Every edit, this session")

        // Without a rule, "this pattern" is not offered: the tool is the default.
        let noRule = ApprovalScopes(approval("bash make", scopes: [.once, .tool]))
        #expect(noRule.sessionDefault == .allowTool)
        #expect(noRule.button.lead == "Allow every bash command this session")
        #expect(noRule.menu.count == 1)

        // Only once: no second button; the line says why.
        let risky = ApprovalScopes(
            approval(
                "bash sudo rm x", scopes: [.once], why: "Asked every time: runs as administrator"))
        #expect(risky.onlyOnce && risky.sessionDefault == nil)
        #expect(risky.onceLine == "Asked every time: runs as administrator")
        #expect(ApprovalScopes(approval("bash x", scopes: [.once])).onceLine == "Asked every time")

        #expect(risky.whyLine == "Asked every time: runs as administrator")
        #expect(bash.whyLine == nil)

        // A grant that is more than a pattern says what it covers, and the why line stays.
        let why = "For this session at most: runs outside the sandbox"
        for (rule, words) in [
            (
                "bash-outside(npm install*)",
                "Allow npm install outside the sandbox for this session"
            ),
            ("bash-exact(git push --force)", "Allow this command for this session"),
            ("read(/srv/data/**)", "Allow reading /srv/data for this session"),
            ("read(.env)", "Allow reading .env for this session"),
        ] {
            let s = ApprovalScopes(
                approval("bash x", scopes: [.once, .rule], rules: [rule], why: why))
            #expect(!s.onlyOnce && s.sessionDefault == .allowSession, "\(rule)")
            #expect(s.whyLine == why, "\(rule)")
            let b = s.button
            #expect(b.lead + b.mono + b.trail == words, "\(rule)")
        }
        #expect(
            ApprovalScopes.sessionGrant(["bash-outside(npm install*)"])! == (
                "Allow ", "npm install", " outside the sandbox for this session"
            ))
        #expect(
            ApprovalScopes.sessionGrant([
                "bash-outside(npm install*)", "bash-exact(npm install && git push -f)",
            ]).map { $0.lead + $0.mono + $0.trail }
                == "Allow npm install outside the sandbox, and this command, for this session")
        #expect(ApprovalScopes.sessionGrant(["bash(cargo test*)"]) == nil)
        #expect(ApprovalScopes.sessionGrant(["read(/srv/**)", "bash-exact(ls)"]) == nil)
        #expect(ApprovalScopes.sessionGrant(["bash-outside(npm*)", "bash(ls*)"]) == nil)

        // An older host: its suggested rule, or the session grant, as before.
        let old = ApprovalScopes(approval("bash ls", scopes: []))
        #expect(old.sessionDefault == .allowSession && !old.onlyOnce)
        #expect(ApprovalScopes.subject("bash(cargo test*)") == "cargo test")
    }

    @Test("a session grant's words are low_view's (words.json)")
    func grantWords() throws {
        let words = try #require(
            try AgentsWordsTests.ui("words.json")["words"] as? [String: String])
        #expect(words["GRANT_OUTSIDE"] == ApprovalScopes.grantOutside)
        #expect(words["GRANT_OUTSIDE_EXACT"] == ApprovalScopes.grantOutsideExact)
        #expect(words["GRANT_EXACT"] == ApprovalScopes.grantExact)
        #expect(words["GRANT_READ"] == ApprovalScopes.grantRead)
    }

    @Test("the fixture's decisions are sent exactly as recorded")
    func fixture() async throws {
        let (host, session) = try await Kit.session("chat_tools_approval", "20261127-0931-r7c2xd")
        try await session.composer.send(
            "The test number_accepts_leading_zeros fails in @src/parse.rs. Fix it.")
        await host.settle()
        let model = session.approvals
        #expect(model.cardKind == .approval)
        model.perform(.allowOnce)
        await model.settle()
        await host.settle()
        #expect(model.cardKind == .question)
        model.perform(.option(1))
        await model.settle()
        await host.settle()
        guard case .approval(let command) = model.current else {
            Issue.record("expected the command's approval, got \(model.pending)")
            return
        }
        #expect(command.suggestedRule == "bash(cargo test*)")
        model.perform(.allowSession)
        await model.settle()
        await host.settle()
        guard case .approval(let risky) = model.current else {
            Issue.record("expected the risky command, got \(model.pending)")
            return
        }
        #expect(risky.risk == ["force-pushes git history"])
        // A risk is offered for this exact command line, for the session at most.
        let scopes = ApprovalScopes(risky)
        #expect(scopes.whyLine == "For this session at most: force-pushes git history")
        #expect(scopes.button.lead == "Allow this command for this session")
        model.openDenyForm()
        model.denyNote = "Don't commit; I'll review the change first."
        model.submitDeny()
        await model.settle()
        await host.settle()
        #expect(model.pending.isEmpty && model.answering == nil)
        let recorded = try Fixture.named("chat_tools_approval").lines
            .filter { $0.isRequest && $0.method == "session.op" }
            .compactMap { $0.message["params"] }
        #expect(host.params(of: "session.op") == recorded)
    }

    @Test("the approval keys do nothing while the composer has focus and holds text")
    func windowKeys() async throws {
        let typing = ApprovalKeyContext(composerFocused: true, composerHasText: true)
        let emptyComposer = ApprovalKeyContext(composerFocused: true, composerHasText: false)
        let elsewhere = ApprovalKeyContext()
        for key in [ApprovalKey.allowOnce, .allowAlways, .deny] {
            let (host, model) = approvals([Self.edit])
            #expect(!model.key(key, typing), "\(key)")
            #expect(!model.key(key, ApprovalKeyContext(dialogOpen: true)), "\(key)")
            await model.settle()
            #expect(Kit.ops(host).isEmpty && !model.denyFormOpen, "\(key)")
        }
        let cases: [(ApprovalKey, ApprovalKeyContext, String?)] = [
            (
                .allowOnce, emptyComposer,
                #"{"type":"approval","data":{"request":1,"decision":{"type":"allow_once"}}}"#
            ),
            (
                .allowOnce, elsewhere,
                #"{"type":"approval","data":{"request":1,"decision":{"type":"allow_once"}}}"#
            ),
            (
                .allowAlways, elsewhere,
                #"{"type":"approval","data":{"request":1,"decision":{"type":"allow_session"}}}"#
            ),
            (.deny, elsewhere, nil),
        ]
        for (key, context, expected) in cases {
            let (host, model) = approvals([Self.edit])
            #expect(model.key(key, context), "\(key)")
            await model.settle()
            #expect(Kit.ops(host).last == (try expected.map(Kit.json)), "\(key)")
            if key == .deny {
                #expect(model.denyFormOpen && model.denyFieldFocus == 1)
            }
        }
        // A plan card: Mod+Enter approves and allows edits, Mod+Shift+Enter asks before each.
        let (planHost, planModel) = approvals([Self.plan])
        #expect(planModel.cardKind == .plan)
        #expect(planModel.key(.allowOnce, elsewhere))
        await planModel.settle()
        #expect(
            Kit.ops(planHost)
                == [
                    try Kit.json(
                        #"{"type":"approval","data":{"request":5,"decision":{"type":"allow_session"}}}"#
                    )
                ])
        let (planHost2, planModel2) = approvals([Self.plan])
        #expect(planModel2.key(.allowAlways, elsewhere))
        await planModel2.settle()
        #expect(Kit.ops(planHost2).first?["data"]?["decision"]?["type"] == "allow_once")
        // A question has no Mod+Enter.
        let (_, question) = approvals([Self.ask])
        #expect(!question.key(.allowOnce, elsewhere))
    }

    @Test("Y, A, N, Esc and the digits work with focus on the card")
    func cardKeys() async throws {
        let focused = ApprovalKeyContext(cardFocused: true)
        let (yHost, yes) = approvals([Self.edit])
        #expect(!yes.key(.yes, ApprovalKeyContext()))
        #expect(yes.key(.yes, focused))
        await yes.settle()
        #expect(Kit.ops(yHost).first?["data"]?["decision"]?["type"] == "allow_once")

        let (aHost, always) = approvals([Self.edit])
        #expect(always.key(.always, focused))
        await always.settle()
        #expect(Kit.ops(aHost).first?["data"]?["decision"]?["type"] == "allow_session")

        // N opens the deny form and leaves focus on the card; N again denies without a note.
        let (nHost, no) = approvals([Self.push])
        #expect(no.key(.no, focused))
        #expect(no.denyFormOpen && no.denyFieldFocus == 0)
        #expect(Kit.ops(nHost).isEmpty)
        #expect(no.key(.no, focused))
        await no.settle()
        #expect(
            Kit.ops(nHost)
                == [
                    try Kit.json(
                        #"{"type":"approval","data":{"request":4,"decision":{"type":"deny","data":{}}}}"#
                    )
                ])

        // Esc closes the form, then stops the turn.
        let (escHost, esc) = approvals([Self.edit])
        esc.perform(.openDeny)
        #expect(esc.key(.escape, focused))
        #expect(!esc.denyFormOpen)
        await esc.settle()
        #expect(Kit.ops(escHost).isEmpty)
        #expect(esc.key(.escape, focused))
        await esc.settle()
        #expect(Kit.ops(escHost) == [try Kit.json(#"{"type":"interrupt"}"#)])
        #expect(!esc.key(.escape, ApprovalKeyContext()))

        let (dHost, digits) = approvals([Self.ask])
        #expect(!digits.key(.digit(1), ApprovalKeyContext()))
        #expect(!digits.key(.digit(3), focused))
        #expect(digits.key(.digit(2), focused))
        await digits.settle()
        #expect(
            Kit.ops(dHost)
                == [
                    try Kit.json(
                        #"{"type":"ask_answer","data":{"request":2,"answer":"Only parser tests"}}"#)
                ])
    }

    @Test("after an answer the card waits for the engine, then goes")
    func answering() async throws {
        let (host, model) = approvals([Self.edit, Self.push])
        #expect(model.moreWaiting == 1)
        model.perform(.allowOnce)
        #expect(model.answering == .allowOnce)
        // Everything else waits.
        model.perform(.allowSession)
        #expect(!model.key(.allowOnce, ApprovalKeyContext()))
        await model.settle()
        #expect(Kit.ops(host).count == 1)
        #expect(model.answering == .allowOnce)
        model.apply(Kit.update(1, pending: [Self.push]))
        #expect(model.answering == nil)
        guard case .approval(let a) = model.current else {
            Issue.record("expected the next approval")
            return
        }
        #expect(a.id == 4 && model.moreWaiting == 0)
        // A failed answer gives the buttons back.
        let failing = FakeHost()
        failing.fail("session.op", .badParams, "no such request")
        let broken = ApprovalsModel(session: Kit.id, client: failing, env: .testing())
        broken.reset(Kit.state(pending: [Self.edit]))
        broken.perform(.allowOnce)
        await broken.settle()
        #expect(broken.answering == nil && broken.lastError == "no such request")
    }

    @Test("a card that arrives takes focus unless the user is typing")
    func arrivalFocus() async throws {
        let (_, model) = try await Kit.session("composer", "20261127-0915-k3f9aq")
        let approvals = model.approvals
        #expect(approvals.focusRequest == 0)
        approvals.apply(Kit.update(1, pending: [Self.edit]))
        #expect(approvals.focusRequest == 1)
        Kit.type("I am typing", into: model.composer)
        approvals.apply(Kit.update(2, pending: [Self.push]))
        #expect(approvals.focusRequest == 1)
        // The same card again is no arrival.
        Kit.type("", into: model.composer)
        approvals.apply(Kit.update(3, pending: [Self.push]))
        #expect(approvals.focusRequest == 1)
    }

    @Test("the card's question is built from the request's title")
    func prompts() {
        let cases: [(String, ApprovalPrompt)] = [
            (
                "edit tests/parser.rs",
                ApprovalPrompt(lead: "Allow edit to ", mono: "tests/parser.rs", trail: "?")
            ),
            (
                "write benches/many0.rs",
                ApprovalPrompt(lead: "Allow writing ", mono: "benches/many0.rs", trail: "?")
            ),
            ("bash cargo test parser", ApprovalPrompt(lead: "Allow this command?")),
            (
                "fetch https://docs.rs/parsekit/latest",
                ApprovalPrompt(lead: "Allow fetching from ", mono: "docs.rs", trail: "?")
            ),
            (
                "read src/lib.rs",
                ApprovalPrompt(lead: "Allow read ", mono: "src/lib.rs", trail: "?")
            ),
            ("todo", ApprovalPrompt(lead: "Allow todo?")),
        ]
        for (title, prompt) in cases {
            #expect(ApprovalPrompt.of(title: title) == prompt, "\(title)")
        }
        #expect(
            ApprovalPrompt.of(title: "edit tests/parser.rs").text
                == "Allow edit to tests/parser.rs?")
    }

    @Test("a labelled call asks in the model's words")
    func labelledPrompts() {
        var r = PendingView.Approval(
            id: RequestID(1), title: "bash cargo test parser", kind: .execute,
            previewKind: .command, label: "Run the parser tests.")
        #expect(r.prompt == ApprovalPrompt(lead: "Run the parser tests?"))
        r.label = "  "
        #expect(r.prompt == ApprovalPrompt(lead: "Allow this command?"))
        r.label = nil
        #expect(r.prompt == ApprovalPrompt(lead: "Allow this command?"))
        #expect(ApprovalPrompt.question(label: "Run it?") == "Run it?")
    }

    @Test("Next request and ] and [ step through the queue without answering; it wraps")
    func nextRequest() async throws {
        let (host, model) = approvals([Self.edit, Self.push, Self.ask])
        #expect(model.current?.id == 1 && model.moreWaiting == 2)
        model.perform(.openDeny)
        #expect(model.denyFormOpen)
        model.step(forward: true)
        #expect(model.current?.id == 4 && !model.denyFormOpen)
        #expect(model.key(.next, ApprovalKeyContext(cardFocused: true)))
        #expect(model.current?.id == 2)
        #expect(model.key(.next, ApprovalKeyContext(cardFocused: true)))
        #expect(model.current?.id == 1)
        #expect(model.key(.previous, ApprovalKeyContext(cardFocused: true)))
        #expect(model.current?.id == 2)
        // Only with focus on the card.
        #expect(!model.key(.next, ApprovalKeyContext(composerFocused: true)))
        // An answer goes to the request on the card.
        model.show(4)
        model.perform(.allowOnce)
        await model.settle()
        #expect(
            Kit.ops(host).last
                == (try Kit.json(
                    #"{"type":"approval","data":{"request":4,"decision":{"type":"allow_once"}}}"#)))
        // Answered, it leaves; the card falls back to the oldest.
        let waiting = Status(busy: true, phase: .waiting, model: "local/m")
        model.reset(Kit.state(waiting, pending: [Self.edit, Self.ask]))
        #expect(model.current?.id == 1 && model.shown == nil)
        // With one request nothing steps.
        let (_, one) = approvals([Self.edit])
        one.step(forward: true)
        #expect(one.current?.id == 1)
        #expect(!one.key(.next, ApprovalKeyContext(cardFocused: true)))
    }
}
