import LowModels
import LowProtocol
import SwiftUI

/// The five tiles (6.13, D2-06): Spend, Tokens, Cache, Speed, Work, and the one selector of
/// the chart's metric. Each is a button: the label in `small` `text_muted`, the value in
/// `metric`, its note on exactly two lines (bug 18; a note alone may wrap onto the second),
/// and a sparkline of the range when the series has three distinct values or more. `surface`, no outline; the tile of the metric
/// shown has a 2 pt `accent` underline. Speed has no metric: it opens the speeds by who
/// pays. Under the tiles, one strip, "Not in the total", for Local, the plan (with "See
/// your limits") and no price (with "Add a price…").
struct UsageTotalsCard: View {
    let model: UsageModel
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
            HStack(alignment: .top, spacing: Tokens.Space.sp8) {
                ForEach(model.tiles) { tile in UsageTileView(model: model, tile: tile) }
            }
            UsageClassLines(model: model)
        }
    }
}

/// One tile.
struct UsageTileView: View {
    let model: UsageModel
    let tile: UsageTile
    @State private var hovered = false
    @State private var speedsOpen = false
    @Environment(\.look) private var look

    var body: some View {
        let pressed = tile.metric != nil && tile.metric == model.metric
        let shape = RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
        Button {
            if let m = tile.metric { model.setMetric(m) } else { speedsOpen.toggle() }
        } label: {
            VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                Text(tile.label)
                    .lowFont(.small)
                    .foregroundStyle(look.color(pressed ? .text : .textMuted))
                Text(tile.value)
                    .lowFont(.metric)
                    .foregroundStyle(look.color(.textStrong))
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
                if tile.note2.isEmpty {
                    // A note alone may take both lines ("ChatGPT plan: about $0.548 at API
                    // prices"); the two lines are kept either way, so tiles line up.
                    Text(tile.note)
                        .lowFont(.small, tabular: true)
                        .foregroundStyle(look.color(.textMuted))
                        .lineLimit(2, reservesSpace: true)
                        .truncationMode(.tail)
                        .fixedSize(horizontal: false, vertical: true)
                } else {
                    ForEach(Array([tile.note, tile.note2].enumerated()), id: \.offset) {
                        _, line in
                        // An empty line keeps its height, so tiles in a row line up.
                        Text(line.isEmpty ? " " : line)
                            .lowFont(.small, tabular: true)
                            .foregroundStyle(look.color(.textMuted))
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                }
                Group {
                    if UsageGeometry.sparkShown(tile.spark) {
                        UsageSparkline(points: tile.spark, lit: pressed)
                    } else {
                        Color.clear
                    }
                }
                .frame(height: 18)
                .padding(.top, Tokens.Space.sp4)
            }
            .padding(look.size.cardPad)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(shape.fill(look.color(.surface)))
            .background(hovered ? shape.fill(look.layer(.hover)) : nil)
            .overlay(alignment: .bottom) {
                if pressed {
                    Rectangle()
                        .fill(look.color(.accent))
                        .frame(height: StatTile.underline)
                        .padding(.horizontal, Tokens.Radius.md)
                        .accessibilityHidden(true)
                }
            }
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .help(
            model.summary.map {
                UsageWords.detailLines($0.total, billing: nil, now: model.reprice)
            } ?? ""
        )
        .accessibility(
            A11yDescriptor(.button, tile.label, value: tile.spoken, state: pressed ? .pressed : []),
            grouping: .combine
        )
        .lowPopover(isPresented: $speedsOpen) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                Text(UsageWords.speedTitle)
                    .lowFont(.smallStrong)
                    .foregroundStyle(look.color(.text))
                ForEach(model.speedLines, id: \.self) { line in
                    Text(line)
                        .lowFont(.small, tabular: true)
                        .foregroundStyle(look.color(.textMuted))
                }
                if model.speedLines.isEmpty {
                    Text(UsageWords.noSpeeds)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                }
            }
            .fixedSize()
        }
    }
}

/// A tile's trend: a 1.5 pt line in `quiet` (`text_muted` when its tile is pressed), the
/// last bucket a dot in `accent`. One `Canvas`; gaps where a bucket has no figure.
struct UsageSparkline: View {
    let points: [Double?]
    var lit = false
    @Environment(\.look) private var look

    var body: some View {
        let line = look.color(lit ? .textMuted : .quiet)
        let dot = look.color(.accent)
        Canvas(opaque: false, rendersAsynchronously: false) { ctx, size in
            guard points.count > 1 else { return }
            let w = size.width - 4
            let h = size.height - 4
            let step = w / Double(points.count - 1)
            var path = Path()
            var open = false
            var last: CGPoint?
            for (i, p) in points.enumerated() {
                guard let p else {
                    open = false
                    continue
                }
                let pt = CGPoint(x: 2 + Double(i) * step, y: 2 + h * (1 - p))
                if open { path.addLine(to: pt) } else { path.move(to: pt) }
                open = true
                last = pt
            }
            ctx.stroke(
                path, with: .color(line),
                style: StrokeStyle(lineWidth: 1.5, lineCap: .round, lineJoin: .round))
            if let last, points.last.flatMap({ $0 }) != nil {
                ctx.fill(
                    Path(ellipseIn: CGRect(x: last.x - 2.5, y: last.y - 2.5, width: 5, height: 5)),
                    with: .color(dot))
            }
        }
        .accessibilityHidden(true)
    }
}

/// "Not in the total" (D2-06): one strip under the tiles, a line per class that has usage.
/// The plan's ends with "See your limits"; the no-price line with "Add a price…".
struct UsageClassLines: View {
    let model: UsageModel
    @State private var addingPrice = false
    @Environment(\.look) private var look

    var body: some View {
        let lines = model.classLines
        if !lines.isEmpty {
            VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                Text(UsageWords.notInTheTotal)
                    .lowFont(.smallStrong)
                    .foregroundStyle(look.color(.textMuted))
                    .accessibilityHidden(true)
                ForEach(lines) { line in classLine(line) }
            }
            .padding(.horizontal, Tokens.Space.sp12)
            .padding(.vertical, Tokens.Space.sp8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
                    .fill(look.color(.surface))
            )
            .accessibilityElement(children: .contain)
            .accessibilityLabel(Text(UsageWords.notInTheTotal))
        }
    }

    private func classLine(_ line: UsageModel.ClassLine) -> some View {
        HStack(spacing: Tokens.Space.sp8) {
            LowIcon(icon(line.kind), size: .small)
                .foregroundStyle(look.color(.textMuted))
                .accessibilityHidden(true)
            Text(line.label)
                .lowFont(.small)
                .foregroundStyle(look.color(.text))
            if !line.detail.isEmpty {
                Text("· " + line.detail)
                    .lowFont(.small, tabular: true)
                    .foregroundStyle(look.color(.textMuted))
                    .accessibilityHidden(true)
            }
            if line.kind == .plan {
                Button(UsageWords.seeLimits) { model.openLimits() }
                    .buttonStyle(.link)
                    .lowFont(.small)
                    .accessibilityAddTraits(.isLink)
            }
            Spacer(minLength: Tokens.Space.sp8)
            if line.kind == .noPrice, let snippet = model.priceSnippet {
                LowButton(UsageWords.addPrice, size: .small) { addingPrice = true }
                    .lowPopover(isPresented: $addingPrice) {
                        VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
                            Text(snippet)
                                .lowFont(.codeSmall)
                                .foregroundStyle(look.color(.text))
                                .textSelection(.enabled)
                                .fixedSize()
                            HStack(spacing: Tokens.Space.sp8) {
                                LowButton(UsageWords.copy, size: .small) { model.copySnippet() }
                                LowButton(UsageWords.openConfig, variant: .ghost, size: .small) {
                                    model.openConfig()
                                }
                            }
                        }
                    }
            }
        }
    }

    private func icon(_ kind: UsageModel.ClassLine.Kind) -> Icon {
        switch kind {
        case .local: .chip
        case .plan: .cloud
        case .noPrice: .info
        }
    }
}
