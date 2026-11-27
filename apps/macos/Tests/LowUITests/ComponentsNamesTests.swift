import Foundation
import LowClient
import Testing

@testable import LowUI

@Suite("Accessible names")
struct ComponentsNamesTests {
    /// `tests/fixtures/ui/a11y-names.txt`, beside the bridge fixtures.
    private func fixture() throws -> [String] {
        let url = Fixture.directory.deletingLastPathComponent()
            .appendingPathComponent("ui/a11y-names.txt")
        return try String(contentsOf: url, encoding: .utf8)
            .split(separator: "\n", omittingEmptySubsequences: true)
            .map(String.init)
    }

    @Test("A11y holds exactly the lines of the fixture, in order, once each")
    func fixtureLines() throws {
        let lines = try fixture()
        #expect(A11y.all == lines)
        #expect(Set(A11y.all).count == A11y.all.count)
    }

    @Test("templates fill their parts and keep the rest")
    func templates() {
        #expect(A11y.project("api-server") == "api-server, project")
        #expect(A11y.session("Fix flaky parser test") == "Fix flaky parser test")
        #expect(A11y.localModel("bonsai-2.5-27b") == "Local model bonsai-2.5-27b")
        #expect(A11y.tool("read", "tests/parser.rs:1-150") == "read tests/parser.rs:1-150")
        #expect(A11y.approvalCard("edit x.rs") == "Approval needed: edit x.rs")
        #expect(A11y.questionCard("Which runner?") == "LOW asks: Which runner?")
        #expect(A11y.option(2, "cargo nextest") == "2: cargo nextest")
        #expect(A11y.text("Thinking · 0:09") == "Thinking · 0:09")
        #expect(A11y.path("src/lexer.rs") == "src/lexer.rs")
        #expect(A11y.diff("src/lexer.rs") == "Diff of src/lexer.rs")
        #expect(A11y.todo("Run the tests") == "Run the tests")
        #expect(A11y.progress("Downloading granite") == "Downloading granite")
        // A value with braces is not read as a template; an unknown part stays.
        #expect(A11y.session("{title}") == "{title}")
        #expect(A11y.fill("{a} and {b}", ["a": "x"]) == "x and {b}")
    }
}
