import Foundation
import LowModels
import LowProtocol
import SwiftUI

/// The four segments the load sequence draws (5.10). The host reports five stages;
/// `weights` and `setup` are both drawn as `load` (`low_view::app::models`' mapping).
public enum LoadSegment: Int, CaseIterable, Hashable, Sendable {
    case start
    case read
    case load
    case warm

    /// The segment a host stage is drawn in; an unknown stage is drawn as `start`.
    public nonisolated static func of(_ stage: LoadStage?) -> LoadSegment {
        switch stage {
        case .read: .read
        case .weights, .setup: .load
        case .warm: .warm
        case .start, .unknown, nil: .start
        }
    }

    /// "Start", "Read", "Load", "Warm".
    public var label: String {
        switch self {
        case .start: "Start"
        case .read: "Read"
        case .load: "Load"
        case .warm: "Warm"
        }
    }
}

/// How a segment of the stage bar is filled (`low_view::app::models::SegmentFill`).
public enum SegmentFill: Hashable, Sendable {
    /// Passed: `ink`.
    case passed
    /// The live one: `accent` filled to this share of the segment, or, with no recorded
    /// load to measure against (`nil`), filled whole in `accent_soft`.
    case live(Double?)
    /// Not reached: `border`.
    case ahead
}

/// The load sequence (ui-spec 5.10): one component for a local model that is loading, in
/// the status line, the model card, the sidebar foot and the new-session state.
///
/// The words are "Loading {model}", then the time left when the host knows it, else the
/// stage's word and the time so far (`low_view::format::load_line`, checked against
/// `load-format.json`); the caller's `detail` follows. Under them, the stage bar:
/// `load_stage` (4) high, four segments `load_stage_gap` (2) apart, passed ones in `ink`,
/// the live one in `accent` filled to its share (whole in `accent_soft` without a record),
/// the rest `border`. Given `started`, the time so far is counted from it, once a second
/// while it shows; nothing ticks once the model is ready, since the caller stops drawing
/// it.
///
///     LoadSequence(model: info.model, stage: info.stage, progress: info.progress,
///                  etaMs: info.etaMs, elapsed: elapsed, onCancel: cancel)
public struct LoadSequence: View {
    let model: String
    let stage: LoadStage?
    let progress: Double?
    let etaMs: Int?
    let elapsed: TimeInterval
    let started: Date?
    let detail: String
    let showsBar: Bool
    let onCancel: (() -> Void)?
    @Environment(\.look) private var look

    /// - Parameters:
    ///   - stage: the stage the host reported; `nil` before the first.
    ///   - progress: the share done against the last recorded load of the model, 0 to 1.
    ///   - etaMs: the time left against the same record.
    ///   - elapsed: the time since the load started, for the words without a record.
    ///   - started: when the load started; the time so far is then counted from it.
    ///   - detail: words after the line (" · needs 2.9 of 4.4 GB").
    ///   - showsBar: draws the stage bar under the words (the status line has no room).
    ///   - onCancel: shows a Cancel button.
    public init(
        model: String, stage: LoadStage? = nil, progress: Double? = nil, etaMs: Int? = nil,
        elapsed: TimeInterval = 0, started: Date? = nil, detail: String = "",
        showsBar: Bool = true, onCancel: (() -> Void)? = nil
    ) {
        self.model = model
        self.stage = stage
        self.progress = progress
        self.etaMs = etaMs
        self.elapsed = elapsed
        self.started = started
        self.detail = detail
        self.showsBar = showsBar
        self.onCancel = onCancel
    }

    // MARK: Words and fills

    /// The word of a host stage: "reading the model" (`format::load_stage_words`).
    public nonisolated static func stageWords(_ stage: LoadStage) -> String {
        switch stage {
        case .start, .unknown: "starting the server"
        case .read: "reading the model"
        case .weights: "loading the weights"
        case .setup: "setting up the model"
        case .warm: "warming up"
        }
    }

    /// The line (`format::load_line`): "Loading bonsai-2.5-27b · about 9 s left" with a
    /// record, else "Loading bonsai-2.5-27b · reading the model · 3 s", else
    /// "Loading bonsai-2.5-27b · 1 s".
    public nonisolated static func line(
        model: String, stage: LoadStage?, etaMs: Int?, elapsed: TimeInterval
    ) -> String {
        if let etaMs {
            return "Loading \(model) · about \(ModelsFormat.estimate(Double(etaMs) / 1000)) left"
        }
        let soFar = ModelsFormat.estimate(max(0, elapsed))
        guard let stage else { return "Loading \(model) · \(soFar)" }
        return "Loading \(model) · \(stageWords(stage)) · \(soFar)"
    }

    /// The words of the frozen signature, as the status line wrote them: "Loading {model}"
    /// and the detail.
    public nonisolated static func words(model: String, detail: String) -> String {
        "Loading \(model)" + detail
    }

    /// The four segments' fills (`app::models::load_view`): the share of the whole load
    /// is kept under 0.9 before Ready, and the live segment is filled to
    /// `progress × 4 − its index`.
    public nonisolated static func segments(stage: LoadStage?, progress: Double?)
        -> [SegmentFill]
    {
        let live = LoadSegment.of(stage).rawValue
        let share = progress.flatMap { $0.isFinite ? min(max($0, 0), 0.9) : nil }
        let n = Double(LoadSegment.allCases.count)
        return LoadSegment.allCases.map { segment in
            let i = segment.rawValue
            if i < live { return .passed }
            if i > live { return .ahead }
            return .live(share.map { min(max($0 * n - Double(i), 0), 1) })
        }
    }

    /// The width of each segment in a bar of `width`, whole points, `gap` between.
    public nonisolated static func segmentWidths(_ width: CGFloat, gap: CGFloat) -> [CGFloat] {
        let n = CGFloat(LoadSegment.allCases.count)
        let each = max(0, ((width - gap * (n - 1)) / n).rounded(.down))
        return LoadSegment.allCases.map { _ in each }
    }

    /// Role, name and value (8.3): a progress indicator named "Loading {model}", its value
    /// "{stage}, about {n} seconds left" or "{stage}, {n} seconds".
    public nonisolated static func descriptor(
        model: String, stage: LoadStage?, etaMs: Int?, elapsed: TimeInterval
    ) -> A11yDescriptor {
        let name = A11y.loadingTemplate.replacingOccurrences(of: "{model}", with: model)
        let words = stage.map(stageWords) ?? stageWords(.start)
        let seconds: Int
        let value: String
        if let etaMs {
            seconds = max(1, Int((Double(etaMs) / 1000).rounded()))
            value = "\(words), about \(seconds) \(seconds == 1 ? "second" : "seconds") left"
        } else {
            seconds = max(1, Int(max(0, elapsed).rounded()))
            value = "\(words), \(seconds) \(seconds == 1 ? "second" : "seconds")"
        }
        return A11yDescriptor(.progressIndicator, name, value: value)
    }

    /// The frozen signature's descriptor: named "Loading {model}", the detail the value.
    public nonisolated static func descriptor(model: String, detail: String) -> A11yDescriptor {
        let name = A11y.loadingTemplate.replacingOccurrences(of: "{model}", with: model)
        let value = detail.trimmingCharacters(in: CharacterSet(charactersIn: " ·"))
        return A11yDescriptor(.progressIndicator, name, value: value)
    }

    // MARK: Drawing

    public var body: some View {
        if let started {
            // The time so far moves once a second; the words carry it.
            TimelineView(.periodic(from: started, by: 1)) { context in
                content(elapsed: max(0, context.date.timeIntervalSince(started)))
            }
        } else {
            content(elapsed: elapsed)
        }
    }

    private func content(elapsed: TimeInterval) -> some View {
        let text = LoadSequence.line(model: model, stage: stage, etaMs: etaMs, elapsed: elapsed)
        return VStack(alignment: .leading, spacing: Tokens.Size.fixed.loadLabelGap) {
            HStack(spacing: Tokens.Space.sp8) {
                words(text)
                if let onCancel {
                    Spacer(minLength: Tokens.Space.sp8)
                    LowButton("Cancel", variant: .ghost, size: .small, action: onCancel)
                }
            }
            if showsBar {
                StageBar(fills: LoadSequence.segments(stage: stage, progress: progress))
            }
        }
        .accessibility(
            LoadSequence.descriptor(model: model, stage: stage, etaMs: etaMs, elapsed: elapsed),
            grouping: .contain)
    }

    /// "Loading " and the rest in `text_muted`, the model in `text`.
    private func words(_ text: String) -> some View {
        let head = "Loading \(model)"
        let rest = text.hasPrefix(head) ? String(text.dropFirst(head.count)) : ""
        return
            (Text("Loading ").foregroundStyle(look.color(.textMuted))
            + Text(model).foregroundStyle(look.color(.text))
            + Text(rest + detail).foregroundStyle(look.color(.textMuted)))
            .lowFont(.small, tabular: true)
            .lineLimit(1)
            .truncationMode(.middle)
            .help(text + detail)
    }
}

/// The stage bar: four segments, `load_stage` high, `load_stage_gap` apart.
struct StageBar: View {
    let fills: [SegmentFill]
    @Environment(\.look) private var look

    var body: some View {
        let height = Tokens.Size.fixed.loadStage
        HStack(spacing: Tokens.Size.fixed.loadStageGap) {
            ForEach(Array(fills.enumerated()), id: \.offset) { _, fill in
                segment(fill)
            }
        }
        .frame(height: height)
        .accessibilityHidden(true)
    }

    private func segment(_ fill: SegmentFill) -> some View {
        let shape = RoundedRectangle(cornerRadius: Tokens.Size.fixed.loadStage / 2)
        return ZStack(alignment: .leading) {
            switch fill {
            case .passed:
                shape.fill(look.color(.ink))
            case .ahead:
                Track(highContrast: look.palette.highContrast, corner: 2)
            case .live(let share?):
                FillLayout(fraction: share) {
                    Track(highContrast: look.palette.highContrast, corner: 2)
                    shape.fill(look.color(.accent))
                }
            case .live(nil):
                shape.fill(look.layer(.accentSoft))
            }
        }
        .frame(maxWidth: .infinity)
    }
}
