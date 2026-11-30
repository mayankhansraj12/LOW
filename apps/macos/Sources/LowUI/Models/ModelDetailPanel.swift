import LowModels
import LowProtocol
import SwiftUI

/// A model's detail panel (6.5, plan-frontier 5.4): `model_detail_w` (420) wide over the
/// page's right edge, fill `raised` with the `overlay` shadow and a `border_subtle` line at
/// its left, padding 20, 16 between parts, scrolling on its own.
///
/// - The head: the model's id in `subheading`, its state chip, and `close`.
/// - The large memory-fit bar of the plan, then the verdict and what it was planned for
///   ("Fits at 64K context with a q8_0 KV cache"); while the host plans, "Planning".
/// - "Context size" and "KV cache": segmented controls; a change asks the host for a plan
///   (`models.plan`) 150 ms after the last one and redraws the bar and the verdict.
/// - Speeds: reading and writing as Benchmark measured them, "—" until it has.
/// - A running model's sessions (a row opens its session) and its server log.
/// - Benchmark and Remove….
struct ModelDetailPanel: View {
    let model: ModelsModel
    let card: ModelsModel.Card
    let sessions: DetailSessions
    @Environment(\.look) private var look

    var body: some View {
        VStack(spacing: 0) {
            head
            CardDivider()
            ScrollView {
                VStack(alignment: .leading, spacing: Tokens.Space.sp16) {
                    if let plan = model.plan { planSection(plan) }
                    speeds
                    sessionList
                    if card.server != nil, let lines = model.logs[card.id], !lines.isEmpty {
                        ServerLogCard(lines: lines) { model.openLog(card.id) }
                    }
                    actions
                }
                .padding(Tokens.Space.sp20)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .frame(width: Tokens.Layout.modelDetailW)
        .frame(maxHeight: .infinity)
        .background(look.color(.raised))
        .overlay(alignment: .leading) {
            Rectangle().fill(look.color(.borderSubtle)).frame(width: Tokens.Stroke.hairline)
        }
        .shadow(color: look.layer(.shadow), radius: 16, x: -4, y: 0)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(ModelsWords.details(of: card.id)))
    }

    private var head: some View {
        HStack(spacing: Tokens.Space.sp8) {
            Text(card.id)
                .lowFont(.subheading)
                .foregroundStyle(look.color(.textStrong))
                .lineLimit(1)
                .truncationMode(.middle)
                .accessibilityAddTraits(.isHeader)
            ForEach(ModelsOutline.cardChips(card), id: \.self) { chip in
                Chip(chip, variant: chip == ModelsWords.running ? .ok : .quiet).fixedSize()
            }
            Spacer(minLength: Tokens.Space.sp8)
            IconButton(.close, name: ModelsWords.closeDetail, size: .small) {
                model.closeDetail()
            }
        }
        .padding(.horizontal, Tokens.Space.sp20)
        .frame(height: look.size.header)
    }

    private func planSection(_ plan: ModelsModel.DetailPlan) -> some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
            if let parts = plan.parts {
                FitBar(MemoryPlan(parts), isLive: card.state == .running)
            }
            HStack(spacing: Tokens.Space.sp8) {
                Chip.fit(FitVerdict(plan.fit)).fixedSize()
                Text(
                    plan.isAsking
                        ? ModelsWords.planning
                        : plan.failure.map(ModelsFormat.sentence)
                            ?? ModelsWords.planLine(
                                FitWords.word(plan.fit), ctx: plan.ctx, kv: plan.kv)
                )
                .lowFont(.small)
                .foregroundStyle(look.color(plan.failure == nil ? .textMuted : .error))
                .lineLimit(2)
            }
            control(ModelsWords.contextSize) {
                Segmented(
                    ModelsWords.contextSize,
                    selection: Binding(get: { plan.ctx }, set: { model.planContext($0) }),
                    segments: ModelsModel.contextSizes.map {
                        Segment($0, ModelsFormat.context($0))
                    })
            }
            control(ModelsWords.kvCache) {
                Segmented(
                    ModelsWords.kvCache,
                    selection: Binding(get: { plan.kv }, set: { model.planKV($0) }),
                    segments: ModelsModel.kvTypes.map { Segment($0, $0) })
            }
        }
    }

    private func control(_ label: String, @ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
            Text(label)
                .lowFont(.small, weight: .medium)
                .foregroundStyle(look.color(.text))
                .accessibilityHidden(true)
            content()
        }
    }

    /// Reading and writing speeds as two stat tiles, "—" until Benchmark measured them.
    private var speeds: some View {
        let (reads, writes) = model.speeds(card.id)
        func value(_ tps: Double?) -> String? {
            tps.flatMap { $0 > 0 ? StatusFormat.speed($0) : nil }
        }
        return VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
            Text(ModelsWords.speeds)
                .lowFont(.small, weight: .medium)
                .foregroundStyle(look.color(.text))
            HStack(spacing: Tokens.Space.sp12) {
                StatTile(
                    ModelsWords.reading, value: value(reads),
                    note: reads == nil ? [ModelsWords.notMeasured] : [])
                StatTile(
                    ModelsWords.writing, value: value(writes),
                    note: writes == nil ? [ModelsWords.notMeasured] : [])
            }
        }
    }

    @ViewBuilder private var sessionList: some View {
        let list = model.sessions(of: card.id)
        if !list.isEmpty {
            VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                Text(ModelsWords.sessionsUsing)
                    .lowFont(.small, weight: .medium)
                    .foregroundStyle(look.color(.text))
                    .accessibilityAddTraits(.isHeader)
                Card {
                    ForEach(Array(list.enumerated()), id: \.element.id) { index, session in
                        if index > 0 { CardDivider() }
                        SessionUseRow(
                            title: sessions.title?(session.id) ?? "\(session.id)",
                            words: session.state.words
                        ) { sessions.open?(session.id) }
                    }
                }
            }
        }
    }

    private var actions: some View {
        HStack(spacing: Tokens.Space.sp8) {
            if card.menu.contains(.benchmark) {
                LowButton(
                    ModelsModel.Card.Action.benchmark.label, size: .small,
                    isLoading: card.benchmarking
                ) {
                    if !card.benchmarking { Task { await model.perform(.benchmark, on: card) } }
                }
            }
            Spacer(minLength: Tokens.Space.sp8)
            if card.menu.contains(.remove) {
                LowButton(ModelsModel.Card.Action.remove.label, variant: .danger, size: .small) {
                    Task { await model.perform(.remove, on: card) }
                }
            }
        }
    }
}

/// A session using the model: its title, and at the right whether it has the model or
/// waits; 40 high.
struct SessionUseRow: View {
    let title: String
    let words: String
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            Interactive { state in
                HStack(spacing: Tokens.Space.sp8) {
                    Text(title)
                        .lowFont(.ui)
                        .foregroundStyle(look.color(.text))
                        .lineLimit(1)
                    Spacer(minLength: Tokens.Space.sp8)
                    Text(words)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                }
                .padding(.horizontal, Tokens.Space.sp12)
                .frame(minHeight: look.scaled(40))
                .rowChrome(state)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .accessibility(A11yDescriptor(.button, title, value: words))
    }
}
