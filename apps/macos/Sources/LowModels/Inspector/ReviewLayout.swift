import Foundation

// The Review tab's width classes, columns and view prefs (ui-spec 6.1.5, plan-design-pass
// 1.7 and 1.12), the Swift twin of `low_view::app::review::{ReviewWidth, code_cols,
// ReviewPrefs, Split}`. Both match `tests/fixtures/ui/review-labels.json`. The widths
// mirror `[layout]` of the token file (LowUI's `Tokens.Layout`); a test keeps them equal.

/// The measurements of `[layout]` the Review tab needs.
public enum ReviewMeasure {
    /// Below this the tab bar is icons only, and Review is `xs`.
    public static let iconTabsBelow: Double = 340
    public static let keepAllFrom: Double = 420
    public static let fileActionsFrom: Double = 480
    public static let trimBelow: Double = 480
    /// One line-number column below this.
    public static let oneNumberBelow: Double = 560
    public static let rail: Double = 240
    public static let railMin: Double = 200
    public static let railMax: Double = 320
    public static let railFrom: Double = 720
    public static let splitFrom: Double = 880
    public static let trackW: Double = 96
    public static let trackWWide: Double = 144
    /// The code font's advance at 12 pt (SF Mono and Hack).
    public static let codeAdvance: Double = 7.22
    /// The marker column ("+", "−", or the comment button).
    public static let markerW: Double = 12
    /// Space kept at the code column's right edge.
    public static let codePadRight: Double = 8
}

/// The Review tab's width classes: what each band shows comes from these.
public enum ReviewWidth: Int, Comparable, Hashable, Sendable, CaseIterable {
    /// 300–339: icons only in the tab bar, "2/6" in the summary, no folders.
    case xs
    /// 340–419, the default 360.
    case s
    /// 420–559: "Keep all", the weight bar, hunk labels on hover.
    case m
    /// From 560: two number columns.
    case l

    public static func of(_ width: Double) -> ReviewWidth {
        if width < ReviewMeasure.iconTabsBelow { return .xs }
        if width < ReviewMeasure.keepAllFrom { return .s }
        if width < ReviewMeasure.oneNumberBelow { return .m }
        return .l
    }

    public static func < (a: ReviewWidth, b: ReviewWidth) -> Bool { a.rawValue < b.rawValue }

    /// The review track's widest.
    public var trackMax: Double {
        switch self {
        case .xs: 72
        case .s: ReviewMeasure.trackW
        case .m, .l: ReviewMeasure.trackWWide
        }
    }

    /// Two line-number columns (old and new) rather than one.
    public var twoNumbers: Bool { self == .l }
    /// The summary bar's full words, else `ReviewWords.fraction`.
    public var words: Bool { self != .xs }
    /// Index rows and file headers show the folder and the kind word.
    public var folders: Bool { self != .xs }
    /// "Keep all", the index's weight bar, and the hunk buttons' labels on hover.
    public var wide: Bool { self >= .m }
}

public enum ReviewLayout {
    /// Shared indentation is trimmed below this width, when the trim pref is on.
    public static func trims(at width: Double) -> Bool { width < ReviewMeasure.trimBelow }

    /// The file header shows "Keep file" and "Revert…" from this width.
    public static func fileActions(at width: Double) -> Bool {
        width >= ReviewMeasure.fileActionsFrom
    }

    /// Review mode's file rail shows in an area this wide.
    public static func rail(at areaWidth: Double) -> Bool { areaWidth >= ReviewMeasure.railFrom }

    /// Review mode's diff pane is side by side.
    public static func split(at paneWidth: Double, _ split: ReviewSplit) -> Bool {
        switch split {
        case .auto: paneWidth >= ReviewMeasure.splitFrom
        case .unified: false
        case .split: true
        }
    }

    /// A line-number column for numbers of `digits` digits: `max(28, digits × ch + 10)`,
    /// rounded up to a whole point.
    public static func numberColumn(digits: Int) -> Double {
        max(28, (Double(max(digits, 1)) * ReviewMeasure.codeAdvance + 10).rounded(.up))
    }

    /// The code columns a diff `width` wide holds with `numbers` number columns of
    /// `digits` digits: 42 at 360 with one column of 3 digits.
    public static func codeColumns(width: Double, digits: Int, numbers: Int) -> Int {
        let code =
            width - Double(numbers) * numberColumn(digits: digits) - ReviewMeasure.markerW
            - ReviewMeasure.codePadRight
        return Int(min(max((code / ReviewMeasure.codeAdvance).rounded(.down), 1), 65_535))
    }

    /// The digits of the largest line number a diff shows.
    public static func digits(_ largest: Int) -> Int { String(max(largest, 1)).count }
}

/// Review mode's "Unified | Split" control: `auto` splits from `review_split_from`.
public enum ReviewSplit: String, Codable, Hashable, Sendable, CaseIterable {
    case auto
    case unified
    case split
}

/// The Review tab's view prefs, saved with the window (`WindowState.review`; egui's
/// `[review]` in `app.toml`).
public struct ReviewPrefs: Codable, Hashable, Sendable {
    /// Long lines wrap with a hanging indent (W); off, they scroll sideways.
    public var wrap = true
    /// Shared indentation is trimmed below `review_trim_below`.
    public var trim = true
    /// Review mode's diff layout.
    public var split = ReviewSplit.auto

    public init(wrap: Bool = true, trim: Bool = true, split: ReviewSplit = .auto) {
        self.wrap = wrap
        self.trim = trim
        self.split = split
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        wrap = try c.decodeIfPresent(Bool.self, forKey: .wrap) ?? true
        trim = try c.decodeIfPresent(Bool.self, forKey: .trim) ?? true
        split = (try? c.decodeIfPresent(ReviewSplit.self, forKey: .split)) ?? .auto
    }

    /// The trim, in columns, for a hunk's code lines at a width.
    public func trimColumns<S: Sequence>(at width: Double, lines: S) -> Int
    where S.Element == String {
        trim && ReviewLayout.trims(at: width) ? DiffWrap.commonIndent(lines) : 0
    }
}
