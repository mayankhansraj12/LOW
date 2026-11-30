import Foundation
import LowClient
import LowModels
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

    /// LowModels sits below LowUI and cannot use `A11y`; the words it gives the views are
    /// these names.
    @Test("the models' words are the names of 8.3")
    @MainActor func modelsWords() {
        #expect(
            SettingsSection.allCases.map(\.title) == [
                A11y.general, A11y.appearance, A11y.providers, A11y.localModels,
                A11y.permissions, A11y.mcpServers, A11y.keybindings, A11y.context,
                A11y.projects, A11y.advanced, A11y.about,
            ])
        #expect(
            ModelsModel.Tab.allCases.map(\.label) == [
                A11y.library, A11y.discover, A11y.activity,
            ])
        #expect(ModelsWords.viewSwitch == A11y.localModelsView)
        #expect(ModelsWords.thisComputer == A11y.thisComputer)
        #expect(SignIn.cardTitle == A11y.useYourChatGPTPlan)
        #expect(SettingsNav.searchName == A11y.searchSettings)
        #expect(OnboardingNames.stepper(.welcome) == "Step 1 of 3")
        #expect(OnboardingModel.Step.allCases.count == 3)
        let note = ComposerControls.of(ComposerSituation(text: "# run cargo fmt first"))
        #expect(note.send?.name == A11y.remember)
        let plain = ComposerControls.of(ComposerSituation(text: "fix it"))
        #expect(plain.send?.name == A11y.send)
        #expect(ReviewWords.changesPill(1) == A11y.filesChanged(1))
        #expect(ReviewWords.changesPill(3) == "3 files changed \u{00b7} Show")
        #expect(A11y.aboutRow("Theme") == "About Theme")
        #expect(ModelsWords.closeDetail == A11y.closeDetails)
        #expect(ModelsWords.addModel == A11y.addAModel)
        #expect(ModelsWords.contextSize == A11y.contextSize)
        #expect(ProviderWords.addProvider == A11y.addAProvider)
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
