import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// Files dropped (7.4, 12.5): ten at most in the composer and in the terminal view, and the
/// rest are told by a toast.
@MainActor
@Suite("Dropped files past ten")
struct DropLimitTests {
    let paths = (1...12).map { "/p/file\($0).rs" }

    @Test("the composer takes ten and tells how many were left out")
    func composer() {
        let composer = ComposerModel(session: "s1", client: FakeHost(), env: .testing())
        var told: [Int] = []
        composer.onLeftOut = { told.append($0) }
        #expect(composer.mention(paths) == 2)
        #expect(composer.draft.split(separator: "@").count == 10)
        #expect(told == [2])
        composer.mention(["/p/one.rs"])
        #expect(told == [2])
        #expect(ComposerModel.leftOut(2) == "2 files were left out")
        #expect(ComposerModel.leftOut(1) == "1 file was left out")
    }

    @Test("the terminal view takes ten too")
    func terminal() {
        let terminal = TerminalModel(session: "s1", client: FakeHost(), env: .testing())
        var told: [Int] = []
        terminal.onLeftOut = { told.append($0) }
        terminal.mention(paths)
        #expect(told == [2])
    }
}
