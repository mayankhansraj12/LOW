import LowModels
import LowProtocol
import SwiftUI

/// The five tiles (6.13): Spend, Tokens, Cache, Speed, Work. Each is a button with its
/// value in `title`, a note in `small` `text_muted` and a sparkline of the range; a click
/// sets the chart's metric, and the tile of the metric shown is pressed. Speed has no
/// metric: it opens the speeds by who pays. Under the tiles, one line per class that has
/// usage: Local, the plan (with "See your limits") and no price (with "Add a price…").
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
                    .lowFont(.title)
                    .foregroundStyle(look.color(.textStrong))
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
                Text(tile.note)
                    .lowFont(.small, tabular: true)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(2, reservesSpace: true)
                    .fixedSize(horizontal: false, vertical: true)
                UsageSparkline(points: tile.spark, lit: pressed)
                    .frame(height: 18)
                    .padding(.top, Tokens.Space.sp4)
            }
            .padding(look.size.cardPad)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(shape.fill(look.color(pressed ? .raised : .surface)))
            .background(hovered ? shape.fill(look.layer(.hover)) : nil)
            .overlay(
                shape.strokeBorder(
                    look.color(pressed ? .borderStrong : .borderSubtle),
                    lineWidth: Tokens.Stroke.hairline)
            )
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

/// One line per class that has usage, under the tiles. The plan's ends with "See your
/// limits"; the no-price line with "Add a price…".
struct UsageClassLines: View {
    let model: UsageModel
    @State private var addingPrice = false
    @Environment(\.look) private var look

    var body: some View {
        let lines = model.classLines
        if !lines.isEmpty {
            VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                ForEach(lines) { line in classLine(line) }
            }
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
