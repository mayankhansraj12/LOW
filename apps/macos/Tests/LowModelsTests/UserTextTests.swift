import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// A user message's typed text, its mentions and the files they attached (5.19).
@Suite("User messages: typed text, mentions, attached files")
struct UserTextTests {
    @Test("the message as typed, and the files its mentions attached as chips")
    func attachments() throws {
        var user: Cell?
        for case .session(let update) in try Fixture.named("chat_tools_approval").events() {
            for case .put(let cell) in update.cells where cell.kind == .user { user = cell }
        }
        let cell = try #require(user)
        let text = UserText(cell.text, attachments: cell.attachments)
        #expect(
            text.typed == "The test number_accepts_leading_zeros fails in @src/parse.rs. Fix it.")
        #expect(text.attachments == ["src/parse.rs"])
        #expect(text.paths == ["src/parse.rs"])
        #expect(
            UserText.runs(text.typed, attached: text.paths) == [
                .plain("The test number_accepts_leading_zeros fails in "),
                .mention(text: "src/parse.rs", path: "src/parse.rs"), .plain(". Fix it."),
            ])
        // A chip names the lines when only some were attached.
        let lines = UserText(
            "Look at @src/lexer.rs:40-52",
            attachments: [Attachment(path: "src/lexer.rs", range: [40, 52], lines: 13)])
        #expect(lines.attachments == ["src/lexer.rs:40-52"])
        #expect(lines.paths == ["src/lexer.rs"])
    }

    @Test("an older host's files appended to the text are left out of it")
    func appended() {
        let two = UserText(
            "Compare @a.rs and @b.rs:3-9\n\n<file path=\"a.rs\">\n 1\tx\n</file>\n\n"
                + "<file path=\"b.rs\">\n 3\ty\n</file>")
        #expect(two.typed == "Compare @a.rs and @b.rs:3-9")
        #expect(two.attachments == ["a.rs", "b.rs"])
        #expect(two.paths == ["a.rs", "b.rs"])
        #expect(UserText("Just text\n\nwith lines").attachments.isEmpty)
    }

    @Test("backticks are code; mentions end before sentence punctuation")
    func runs() {
        #expect(
            UserText.runs("Run `cargo test` on @src/lib.rs:40-52, then @Cargo.toml.") == [
                .plain("Run "), .code("cargo test"), .plain(" on "),
                .mention(text: "src/lib.rs:40-52", path: "src/lib.rs"), .plain(", then "),
                .mention(text: "Cargo.toml", path: "Cargo.toml"), .plain("."),
            ])
        // Only attached files count when the attachments are known.
        #expect(
            UserText.runs("ask @alice about @a.rs", attached: ["a.rs"]) == [
                .plain("ask @alice about "), .mention(text: "a.rs", path: "a.rs"),
            ])
        // An address is not a mention; an unclosed backtick is text.
        #expect(UserText.runs("mail me@example.com `x") == [.plain("mail me@example.com `x")])
        #expect(UserText.path(of: "src/a.rs:7") == "src/a.rs:7")
    }

    @Test("long messages show their first lines")
    func lines() {
        let user = UserText((1...48).map { "line \($0)" }.joined(separator: "\n"))
        #expect(user.lines.count == 48)
        #expect(user.head(10).split(separator: "\n").last == "line 10")
    }
}
