import Foundation
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

@MainActor
@Suite("Status glyphs, the spinner, progress and memory-fit bars")
struct ComponentsStatusTests {
    @Test("the nine states have the glyph, colour and word of 5.9")
    func states() {
        let table: [(StatusKind, Glyph?, ColorRole, String)] = [
            (.idle, nil, .textDisabled, "Idle"),
            (.starting, .halfRing, .accent, "Starting"),
            (.running, .ringDot, .accent, "Working"),
            (.needsApproval, .diamondFilled, .warning, "Needs approval"),
            (.asked, .diamondDot, .warning, "Asked a question"),
            (.failed, .cross, .error, "Failed"),
            (.finished, .dot, .accent, "Finished"),
            (.queued, .clock, .textMuted, "Queued"),
            (.disconnected, .dash, .textDisabled, "Disconnected"),
        ]
        #expect(table.map(\.0) == StatusKind.allCases)
        for (kind, glyph, role, word) in table {
            #expect(kind.glyph == glyph, "\(kind)")
            #expect(kind.word == word)
            if glyph != nil { #expect(kind.role == role, "\(kind)") }
        }
        // The second line of a session row (5.13).
        #expect(StatusKind.needsApproval.lineRole == .warning)
        #expect(StatusKind.asked.lineRole == .warning)
        #expect(StatusKind.failed.lineRole == .error)
        #expect(StatusKind.disconnected.lineRole == .textDisabled)
        #expect(StatusKind.running.lineRole == .textMuted)
    }

    @Test("a session's state comes from its status, or the host being down")
    func fromStatus() {
        for status in SessionStatus.allCases where status != .unknown {
            #expect(StatusKind(status).rawValue == status.rawValue)
            #expect(StatusKind(status, connected: false) == .disconnected)
        }
        #expect(StatusKind(.unknown) == .idle)
    }

    @Test("tool results and to-dos are marked as 5.9 and 5.24 say")
    func toolsAndTodos() {
        #expect(ToolState.done.glyph == .check && ToolState.done.role == .success)
        #expect(ToolState.failed.glyph == .cross && ToolState.failed.role == .error)
        #expect(ToolState.waiting.glyph == .diamondFilled && ToolState.waiting.role == .warning)
        #expect(ToolState.denied.glyph == .dash && ToolState.denied.role == .textMuted)
        #expect(ToolState.stopped.glyph == .dash && ToolState.stopped.role == .textMuted)
        #expect(ToolState.running.glyph == .spinner && ToolState.running.role == nil)
        #expect(
            TodoStatus.pending.glyph == .todoPending && TodoStatus.pending.glyphRole == .textMuted)
        #expect(
            TodoStatus.inProgress.glyph == .todoProgress
                && TodoStatus.inProgress.glyphRole == .accent)
        #expect(TodoStatus.done.glyph == .check && TodoStatus.done.glyphRole == .success)
    }

    @Test("the spinner steps 45 degrees 8 times a second, 4 while reading or in low memory")
    func spinner() {
        #expect(Spinner.interval(look: Look(), reading: false) == 0.125)
        #expect(Spinner.interval(look: Look(), reading: true) == 0.25)
        #expect(Spinner.interval(look: Look(lowMemory: true), reading: false) == 0.25)
        let start = Date(timeIntervalSinceReferenceDate: 1000)
        #expect(Spinner.angle(at: start, interval: 0.125) == 0)
        #expect(Spinner.angle(at: start + 0.124, interval: 0.125) == 0)
        #expect(Spinner.angle(at: start + 0.125, interval: 0.125) == 45)
        #expect(Spinner.angle(at: start + 0.875, interval: 0.125) == 315)
        #expect(Spinner.angle(at: start + 1, interval: 0.125) == 0)
        #expect(Spinner.angle(at: start + 0.25, interval: 0.25) == 45)
        #expect(Spinner.descriptor == A11yDescriptor(.progressIndicator, "Working"))
    }

    @Test("progress bars fill whole points, in the colour of their state")
    func progress() throws {
        #expect(ProgressBar.filledWidth(0.5, of: 160) == 80)
        #expect(ProgressBar.filledWidth(0.333, of: 100) == 33)
        #expect(ProgressBar.filledWidth(0.336, of: 100) == 34)
        #expect(ProgressBar.filledWidth(1.4, of: 100) == 100)
        #expect(ProgressBar.filledWidth(-1, of: 100) == 0)
        #expect(ProgressState.running.fill == .accent)
        #expect(ProgressState.paused.fill == .textMuted)
        #expect(ProgressState.failed.fill == .error)
        let size = try #require(
            renderedSize(ProgressBar("x", value: 0.5).frame(width: 100), Look()))
        #expect(size.height == 4)
        let thin = try #require(
            renderedSize(ProgressBar("x", value: 0.5, thin: true).frame(width: 100), Look()))
        #expect(thin.height == 2)
    }

    @Test("memory is written as the shared formatter writes it")
    func memory() {
        #expect(FitBar.memory(10_854) == "10.6 GB")
        #expect(FitBar.memory(16_384) == "16.0 GB")
        #expect(FitBar.memory(512) == "512 MB")
        #expect(FitBar.memory(410) == "410 MB")
        #expect(FitBar.memory(8090, of: 10_854) == "7.9 of 10.6 GB")
        #expect(FitBar.memory(412, of: 3482) == "412 MB of 3.4 GB")
    }

    @Test("fit-bar parts are round(part / budget * width) wide; over budget, they fill it")
    func fitBar() throws {
        let plan = MemoryPlan(weightsMb: 5530, kvCacheMb: 2150, computeMb: 410, budgetMb: 10_854)
        #expect(plan.totalMb == 8090 && plan.freeMb == 2764 && !plan.isOverBudget)
        let widths = FitBar.segmentWidths(plan, width: 420)
        #expect(widths == [214, 83, 16])
        for (w, part) in zip(widths, [5530.0, 2150, 410]) {
            #expect(w == CGFloat((part / 10_854 * 420).rounded()))
        }
        #expect(FitBar.total(plan) == "7.9 of 10.6 GB")
        #expect(FitBar.planText(plan, context: "64K") == "would use 7.9 of 10.6 GB at 64K context")
        let over = MemoryPlan(weightsMb: 8900, kvCacheMb: 2000, computeMb: 570, budgetMb: 10_854)
        #expect(over.isOverBudget)
        #expect(FitBar.segmentWidths(over, width: 100).reduce(0, +) >= 99)
        // 5.10's example says "0.6 GB more"; 7.9 writes amounts below 1 GB in whole MB.
        #expect(
            FitBar.total(over)
                == "needs 11.2 GB, 616 MB more than this computer has for models")
        #expect(FitBar.parts(plan).map(\.role) == [.accent, .user, .tool])
        let empty = MemoryPlan(weightsMb: 0, kvCacheMb: 0, computeMb: 0, budgetMb: 0)
        #expect(FitBar.segmentWidths(empty, width: 100) == [0, 0, 0])
        let full = try #require(renderedSize(FitBar(plan).frame(width: 420), Look()))
        #expect(full.height > 8)
        let thin = try #require(renderedSize(FitBar(plan, form: .plan).frame(width: 420), Look()))
        #expect(thin.height == 4)
    }
}
