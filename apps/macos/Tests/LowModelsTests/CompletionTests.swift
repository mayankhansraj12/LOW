import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

@MainActor
@Suite("Composer completion: / and @ open it, typing filters, Enter and Tab insert")
struct CompletionTests {
    typealias Kit = DockTestKit

    @Test("the word to complete: / at the start, @ at the start or after white space")
    func triggers() {
        func find(_ text: String, _ caret: Int? = nil) -> ComposerTrigger? {
            ComposerTrigger.find(in: text, caret: caret ?? text.utf16.count)
        }
        #expect(find("/") == ComposerTrigger(kind: .commands, start: 0, end: 1, query: ""))
        #expect(find("/mo") == ComposerTrigger(kind: .commands, start: 0, end: 3, query: "mo"))
        // The caret inside the word: the query is what is before it, the word all of it.
        #expect(find("/mode", 3) == ComposerTrigger(kind: .commands, start: 0, end: 5, query: "mo"))
        #expect(find("// not a command") == nil)
        #expect(find("say /mode") == nil)
        #expect(find("/mode plan") == nil)
        #expect(find("@") == ComposerTrigger(kind: .files, start: 0, end: 1, query: ""))
        #expect(
            find("fix @src/pa") == ComposerTrigger(kind: .files, start: 4, end: 11, query: "src/pa")
        )
        #expect(find("line one\n@te")?.query == "te")
        #expect(find("mail me@example.com") == nil)
        #expect(find("fix @src/pa then") == nil)
        // Offsets are UTF-16: a word after an emoji.
        #expect(find("😀 @a") == ComposerTrigger(kind: .files, start: 3, end: 5, query: "a"))
    }

    @Test("commands match by prefix first, then by subsequence")
    func matching() throws {
        let commands = try Kit.hello().commands
        let names = { (q: String) in
            ComposerCompletion.commands(commands, matching: q).map(\.name)
        }
        #expect(names("co") == ["/context", "/compact"])
        #expect(
            names("m") == ["/mode", "/model", "/memory", "/models", "/mouse", "/compact", "/theme"])
        #expect(names("TH") == ["/theme", "/thinking", "/attach", "/detach"])
        #expect(names("zz").isEmpty)
        // Every slash command for an empty query; `# <note>` is not one.
        #expect(names("") == commands.map(\.name).filter { $0.hasPrefix("/") })
        #expect(!names("").contains("# <note>"))
    }

    @Test("/ opens command completion; arrows move and wrap; Enter inserts with a space")
    func commands() throws {
        let composer = try Kit.composer()
        Kit.type("/", into: composer)
        let open = try #require(composer.completion)
        #expect(open.kind == .commands && open.isVisible)
        #expect(open.items.count == 26)
        Kit.type("/m", into: composer)
        #expect(
            composer.completion?.items.map(\.insert) == [
                "/mode", "/model", "/memory", "/models", "/mouse", "/compact", "/theme",
            ])
        #expect(composer.completion?.selected == 0)
        #expect(composer.key(.down) == .handled)
        #expect(composer.completion?.current?.insert == "/model")
        #expect(composer.key(.up) == .handled)
        #expect(composer.key(.up) == .handled)
        #expect(composer.completion?.current?.insert == "/theme")
        #expect(composer.key(.down) == .handled)
        #expect(composer.completion?.current?.insert == "/mode")
        composer.selectCompletion(2)
        #expect(composer.key(.enter([])) == .handled)
        #expect(composer.draft == "/memory ")
        #expect(composer.caret == 8)
        #expect(composer.completion == nil)
        // The command's arguments and description come with the item.
        guard
            case .command(let mode) = ComposerCompletionItem(.command(try Kit.hello().commands[1]))
                .content
        else { return }
        #expect(mode.args == "plan|ask|accept-edits|auto|allow-all")
    }

    @Test("the session's own commands are completed after the host's")
    func userCommands() throws {
        var state = Kit.state()
        state.commands = [
            CommandInfo(name: "/review", args: "<file>", about: "review a file for bugs"),
            CommandInfo(name: "/release-notes", args: "", about: "draft the release notes"),
        ]
        let composer = try Kit.composer(FakeHost(), state)
        Kit.type("/re", into: composer)
        let names = composer.completion?.items.map(\.insert) ?? []
        #expect(names.contains("/review") && names.contains("/release-notes"))
        #expect(names.first == "/rewind", "the host's first")
        #expect(composer.commands.last?.about == "draft the release notes")
    }

    @Test("nothing matches: one disabled line; Enter keeps it and says so; Tab lists them all")
    func noMatch() async throws {
        let host = FakeHost()
        let composer = try Kit.composer(host)
        Kit.type("/zz", into: composer)
        let c = try #require(composer.completion)
        #expect(c.items.isEmpty && c.isVisible)
        #expect(c.kind.emptyText == "No commands match")
        #expect(ComposerCompletionKind.files.emptyText == "No files match")
        #expect(composer.statusHint == "No command /zz · Tab to see them")
        #expect(composer.statusAlerts)
        // Enter does not send it as text: it stays, and the status line says how.
        #expect(composer.key(.enter([])) == .handled)
        await composer.settle()
        #expect(host.params(of: "session.send").isEmpty)
        #expect(composer.draft == "/zz")
        #expect(
            composer.statusHint
                == "No command /zz · Tab to see them, or start with // to send it as text")
        // Tab lists every command; the choice takes the name's place.
        #expect(composer.key(.tab) == .handled)
        #expect(composer.completion?.items.count == 26)
        #expect(composer.key(.down) == .handled)
        #expect(composer.key(.enter([])) == .handled)
        #expect(composer.draft == "/mode ")
        // With arguments after it, the caret after them: the same.
        Kit.type("/zz now", into: composer)
        #expect(composer.completion == nil)
        #expect(composer.key(.tab) == .handled)
        #expect(composer.completion?.items.count == 26)
        #expect(composer.key(.enter([])) == .handled)
        #expect(composer.draft == "/help now")
        // Esc closes the list.
        Kit.type("/zz", into: composer)
        #expect(composer.key(.tab) == .handled)
        #expect(composer.key(.escape) == .handled)
        #expect(composer.completion == nil && composer.draft == "/zz")
    }

    @Test("Enter on a command typed in full sends it; an alias opens no popup")
    func enterRuns() async throws {
        let host = FakeHost()
        host.reply(RPC.SessionSend.self, with: SendResult(action: .sent))
        let composer = try Kit.composer(host)
        Kit.type("/compact", into: composer)
        #expect(composer.completion?.isVisible == true)
        #expect(composer.key(.enter([])) == .handled)
        await composer.settle()
        #expect(host.params(of: "session.send").map { $0["text"] } == ["/compact"])
        Kit.type("/ask", into: composer)
        #expect(composer.completion == nil)
        #expect(composer.commandValidity == .known)
        #expect(composer.statusHint == nil || composer.statusHint?.contains("No command") == false)
    }

    @Test("Esc closes the popup and keeps the text; it opens again for a new word")
    func dismiss() throws {
        let composer = try Kit.composer()
        Kit.type("/co", into: composer)
        #expect(composer.key(.escape) == .handled)
        #expect(composer.completion == nil && composer.draft == "/co")
        Kit.type("/com", into: composer)
        #expect(composer.completion == nil)
        Kit.type("", into: composer)
        Kit.type("/", into: composer)
        #expect(composer.completion?.isVisible == true)
        // Typing a space ends the word and closes the popup.
        Kit.type("/mode ", into: composer)
        #expect(composer.completion == nil)
    }

    @Test("@ asks the host for files, waits for the last keystroke, and inserts the path")
    func files() async throws {
        let (host, model) = try await Kit.session("chat_tools_approval", "20261127-0931-r7c2xd")
        let composer = model.composer
        Kit.type("The test fails in @src/pa", into: composer)
        // Until the host answers, nothing is drawn.
        #expect(composer.completion?.isVisible == false)
        await composer.settle()
        let c = try #require(composer.completion)
        #expect(c.isVisible && !c.isLoading)
        #expect(
            c.items.map(\.insert) == ["@src/parse.rs", "@src/parser/", "@src/parser/number.rs"])
        #expect(
            host.params(of: "complete.files")
                == [try Kit.json(#"{"id":"20261127-0931-r7c2xd","query":"src/pa","limit":50}"#)])
        guard case .file(let folder) = c.items[1].content else {
            Issue.record("expected a file item")
            return
        }
        #expect(folder.dir)
        #expect(composer.key(.enter([])) == .handled)
        #expect(composer.draft == "The test fails in @src/parse.rs ")
        // A word already followed by a space: the space is stepped over, not doubled.
        Kit.type("see @src/pa then", into: composer)
        composer.edited("see @src/pa then", caret: 11)
        await composer.settle()
        #expect(composer.key(.tab) == .handled)
        #expect(composer.draft == "see @src/parse.rs then")
        #expect(composer.caret == 18)
    }

    @Test("file queries wait 80 ms after the last keystroke")
    func debounce() async throws {
        let host = FakeHost()
        host.on(RPC.CompleteFiles.self) { query in
            FileList(items: [FileItem(path: query.query + ".rs")])
        }
        let composer = try Kit.composer(host)
        composer.fileDelay = .milliseconds(40)
        for text in ["@s", "@sr", "@src"] { Kit.type(text, into: composer) }
        await composer.settle()
        #expect(host.params(of: "complete.files").map { $0["query"] } == ["src"])
        #expect(composer.completion?.items.map(\.insert) == ["@src.rs"])
        #expect(ComposerModel.fileDebounce == .milliseconds(80))
        // While a new query is out, the last items stay.
        Kit.type("@src/", into: composer)
        #expect(composer.completion?.isLoading == true)
        #expect(composer.completion?.items.map(\.insert) == ["@src.rs"])
        await composer.settle()
        #expect(composer.completion?.items.map(\.insert) == ["@src/.rs"])
    }

    @Test("a disabled composer opens no popup")
    func disabled() throws {
        let composer = try Kit.composer()
        composer.unavailable = "Set up a model to start"
        Kit.type("/", into: composer)
        #expect(composer.completion == nil)
    }
}
