import LowModels
import Testing

@testable import LowUI

/// LowModels sits below LowUI and cannot read the tokens: the Review tab's measurements it
/// keeps (`ReviewMeasure`) are `[layout]`'s.
@Suite("Review measurements are the tokens'")
struct ReviewMeasureTests {
    @Test("ReviewMeasure mirrors Tokens.Layout")
    func mirror() {
        let l = Tokens.Layout.self
        #expect(ReviewMeasure.iconTabsBelow == Double(l.inspectorIconTabsBelow))
        #expect(ReviewMeasure.keepAllFrom == Double(l.reviewKeepAllFrom))
        #expect(ReviewMeasure.fileActionsFrom == Double(l.reviewFileActionsFrom))
        #expect(ReviewMeasure.trimBelow == Double(l.reviewTrimBelow))
        #expect(ReviewMeasure.oneNumberBelow == Double(l.diffOneNumberBelow))
        #expect(ReviewMeasure.rail == Double(l.reviewRail))
        #expect(ReviewMeasure.railMin == Double(l.reviewRailMin))
        #expect(ReviewMeasure.railMax == Double(l.reviewRailMax))
        #expect(ReviewMeasure.railFrom == Double(l.reviewRailFrom))
        #expect(ReviewMeasure.splitFrom == Double(l.reviewSplitFrom))
        #expect(ReviewMeasure.trackW == Double(l.reviewTrackW))
        #expect(ReviewMeasure.trackWWide == Double(l.reviewTrackWWide))
    }

    @Test("the word marks' and the plan's live rows' limits are the tokens'")
    func limits() {
        #expect(DiffWords.maxLines == Tokens.Limits.wordMarksMaxLines)
        #expect(PlanEdits.liveRows == TranscriptSteps.liveRows)
    }
}
