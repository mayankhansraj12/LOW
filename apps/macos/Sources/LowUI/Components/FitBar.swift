import SwiftUI

/// What a local model takes of this machine's memory budget, in MiB, as the fit planner
/// plans it (5.10; per running server in the model overview, 11.4 D8).
public struct MemoryPlan: Hashable, Sendable {
    public var weightsMb: Int
    public var kvCacheMb: Int
    public var computeMb: Int
    /// GPU memory free minus the headroom: the full width of the bar.
    public var budgetMb: Int

    public init(weightsMb: Int, kvCacheMb: Int, computeMb: Int, budgetMb: Int) {
        self.weightsMb = weightsMb
        self.kvCacheMb = kvCacheMb
        self.computeMb = computeMb
        self.budgetMb = budgetMb
    }

    /// The three parts together.
    public var totalMb: Int { weightsMb + kvCacheMb + computeMb }
    /// What is left of the budget.
    public var freeMb: Int { max(0, budgetMb - totalMb) }
    /// The plan needs more than the budget.
    public var isOverBudget: Bool { totalMb > budgetMb }
}

/// The forms of the memory-fit bar (5.10).
public enum FitBarForm: Hashable, Sendable {
    /// A running model: the label row, a bar 8 high and the legend, 8 apart.
    case full
    /// A plan for a model that is not running: a bar 4 high with its parts at 60 %
    /// opacity, no legend. Its one line of text (`FitBar.planText`) sits where the screen
    /// puts it.
    case plan
}

/// The memory-fit bar (ui-spec 5.10): what a local model takes of this machine's memory
/// budget. Parts in order, 1 pt apart, in the ink ramp (3.3): weights, KV cache, compute
/// buffers; a running model's weights are `accent` (3.3 rule 8, D2-10). What is left of
/// the track is free. Over budget, the bar is full and its last 8 pt are `error`. In the
/// high-contrast profile the track is an outline; in `mono` the parts differ by order and
/// gaps, and the legend carries the meaning.
public struct FitBar: View {
    let plan: MemoryPlan
    let form: FitBarForm
    let isLive: Bool
    @Environment(\.look) private var look

    /// - Parameter isLive: the model runs, so its weights are `accent`; by default the
    ///   full form is live and the plan form is not.
    public init(_ plan: MemoryPlan, form: FitBarForm = .full, isLive: Bool? = nil) {
        self.plan = plan
        self.form = form
        self.isLive = isLive ?? (form == .full)
    }

    /// One part of the bar and the legend: `role` at `opacity`.
    public struct Part: Hashable, Sendable {
        public var name: String
        public var mb: Int
        public var role: ColorRole
        /// The ink ramp's step for a part in `text`; 1 for `accent`.
        public var opacity: Double = 1
    }

    /// The parts in the bar's order: the ink ramp's first three steps of `text`, the
    /// weights in `accent` while the model runs.
    public nonisolated static func parts(_ plan: MemoryPlan, isLive: Bool = true) -> [Part] {
        let ramp = Tokens.inkRamp
        return [
            isLive
                ? Part(name: "Weights", mb: plan.weightsMb, role: .accent)
                : Part(name: "Weights", mb: plan.weightsMb, role: .text, opacity: ramp[0]),
            Part(name: "KV cache", mb: plan.kvCacheMb, role: .text, opacity: ramp[1]),
            Part(name: "Compute", mb: plan.computeMb, role: .text, opacity: ramp[2]),
        ]
    }

    /// The width of each part in a bar of `width`: `round(part / budget * width)`; over
    /// budget, each part's share of the whole plan, so the parts fill the bar.
    public nonisolated static func segmentWidths(_ plan: MemoryPlan, width: CGFloat) -> [CGFloat] {
        let whole = Double(plan.isOverBudget ? plan.totalMb : plan.budgetMb)
        guard whole > 0 else { return parts(plan).map { _ in 0 } }
        return parts(plan).map { CGFloat((Double($0.mb) / whole * Double(width)).rounded()) }
    }

    /// An amount of memory from MiB, as `low_view::format::memory` writes it: from 1 GB in
    /// GB with one decimal ("10.6 GB"), else in whole MB ("410 MB").
    public nonisolated static func memory(_ mib: Int) -> String {
        let mib = max(0, mib)
        guard mib >= 1024 else { return "\(mib) MB" }
        return "\(tenths((mib * 10 + 512) / 1024)) GB"
    }

    /// A part of a whole, the unit said once when both share it: "7.9 of 10.6 GB",
    /// "412 MB of 3.4 GB".
    public nonisolated static func memory(_ part: Int, of whole: Int) -> String {
        let p = memory(part)
        let w = memory(whole)
        let pp = p.split(separator: " ")
        let wp = w.split(separator: " ")
        if pp.count == 2, wp.count == 2, pp[1] == wp[1] { return "\(pp[0]) of \(w)" }
        return "\(p) of \(w)"
    }

    /// The text at the right of the label row: the total of the budget, or by how much
    /// the plan is over it.
    public nonisolated static func total(_ plan: MemoryPlan) -> String {
        if plan.isOverBudget {
            return "needs \(memory(plan.totalMb)), \(memory(plan.totalMb - plan.budgetMb)) more "
                + "than this computer has for models"
        }
        return memory(plan.totalMb, of: plan.budgetMb)
    }

    /// The line of a plan's thin form: "would use 3.1 of 10.6 GB at 64K context".
    public nonisolated static func planText(_ plan: MemoryPlan, context: String) -> String {
        "would use \(memory(plan.totalMb, of: plan.budgetMb)) at \(context) context"
    }

    /// Role, name and value (8.3): an image named Memory, its value the amounts in words:
    /// "7.9 of 10.6 gigabytes. Weights 5.4, KV cache 2.1, compute 0.4, free 2.7".
    public nonisolated static func descriptor(_ plan: MemoryPlan) -> A11yDescriptor {
        func gb(_ mib: Int) -> String { tenths((max(0, mib) * 10 + 512) / 1024) }
        var value = "\(gb(plan.totalMb)) of \(gb(plan.budgetMb)) gigabytes. "
        value += "Weights \(gb(plan.weightsMb)), KV cache \(gb(plan.kvCacheMb)), "
        value += "compute \(gb(plan.computeMb)), free \(gb(plan.freeMb))"
        return A11yDescriptor(.image, A11y.memory, value: value)
    }

    private nonisolated static func tenths(_ t: Int) -> String {
        "\(t / 10).\(t % 10)"
    }

    public var body: some View {
        Group {
            switch form {
            case .full:
                VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                    HStack(alignment: .firstTextBaseline) {
                        Text(A11y.memory)
                        Spacer(minLength: Tokens.Space.sp8)
                        // Numbers are never cut (5.1): the over-budget sentence wraps.
                        Text(FitBar.total(plan))
                            .multilineTextAlignment(.trailing)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .lowFont(.small, weight: .medium, tabular: true)
                    .foregroundStyle(look.color(.text))
                    bar(height: 8, corner: 4, opacity: 1)
                    legend
                }
            case .plan:
                bar(
                    height: Tokens.Size.fixed.progress, corner: Tokens.Size.fixed.progress / 2,
                    opacity: 0.6)
            }
        }
        .accessibility(FitBar.descriptor(plan), grouping: .combine)
    }

    private func bar(height: CGFloat, corner: CGFloat, opacity: Double) -> some View {
        ZStack(alignment: .leading) {
            Track(highContrast: look.palette.highContrast, corner: corner)
            FitPartsLayout(plan: plan, gap: Tokens.Stroke.hairline) {
                ForEach(FitBar.parts(plan, isLive: isLive), id: \.name) { part in
                    Rectangle().fill(look.color(part.role).opacity(part.opacity))
                }
            }
            .opacity(opacity)
            if plan.isOverBudget {
                Rectangle()
                    .fill(look.color(.error))
                    .frame(width: 8)
                    .frame(maxWidth: .infinity, alignment: .trailing)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: corner, style: .continuous))
        .frame(height: height)
    }

    private var legend: some View {
        let entries =
            FitBar.parts(plan, isLive: isLive).map { ($0.name, $0.mb, Optional($0)) }
            + [("Free", plan.freeMb, Part?.none)]
        // As the mockup lays it out: parts 16 apart, wrapping 4 apart; inside a part 6.
        return FlowLayout(spacing: Tokens.Space.sp16, lineSpacing: Tokens.Space.sp4) {
            ForEach(entries, id: \.0) { name, mb, part in
                HStack(spacing: Tokens.Space.sp6) {
                    legendSquare(part)
                    Text(name).foregroundStyle(look.color(.textMuted))
                    Text(FitBar.memory(mb))
                        .lowFont(.small, weight: .medium, tabular: true)
                        .foregroundStyle(look.color(.text))
                }
                .lineLimit(1)
                .fixedSize()
            }
        }
        .lowFont(.small)
    }

    @ViewBuilder private func legendSquare(_ part: Part?) -> some View {
        let shape = RoundedRectangle(cornerRadius: 2, style: .continuous)
        Group {
            if let part {
                shape.fill(look.color(part.role).opacity(part.opacity))
            } else {
                // Free: the colour of the track, an outline in the high-contrast profile.
                Track(highContrast: look.palette.highContrast, corner: 2)
            }
        }
        .frame(width: 8, height: 8)
    }
}
