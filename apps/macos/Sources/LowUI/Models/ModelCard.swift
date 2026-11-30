import LowModels
import SwiftUI

/// A local model's card in the Library (6.5, plan-frontier 5.4), at least 280 wide:
/// padding 16, 12 between its parts. The title row has the model's id in `subheading` and
/// its state chip at the right ("Running", "Loading", "Could not load", or a stopped
/// model's fit); under it the meta line in `small` `text_muted`, the file in the mono
/// font, ending "· default" for the default model (as the egui card). A loading model shows the load sequence. When the host sends
/// the plan's parts (11.4, D8) the memory-fit bar follows: the full bar for a running
/// model, the thin plan bar and its caption ("would use 3.1 of 10.6 GB at 64K context",
/// bug 19) for a stopped one. In low-memory mode a stopped model whose plan leaves less
/// than 1 GB of memory has a warning banner (10.3). A running model's facts follow, under
/// a `border_subtle` line: its speeds as Benchmark measured them, and its sessions. At the
/// foot, its one button (D2-10) and the `more` menu with the rest. A click on the card
/// opens its detail panel.
struct ModelCard: View {
    let card: ModelsModel.Card
    let isBusy: Bool
    var loadingSince: Date?
    let perform: (ModelsModel.Card.Action) -> Void
    @Environment(\.look) private var look

    var body: some View {
        Card {
            VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
                VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
                    titleRow
                    metaRow
                }
                if let load = card.load {
                    LoadSequence(
                        model: card.id, stage: load.stage, progress: load.progress,
                        etaMs: load.etaMs, started: loadingSince)
                }
                if let memory = card.memory {
                    if card.state == .running {
                        FitBar(MemoryPlan(memory))
                    } else {
                        VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                            FitBar(MemoryPlan(memory), form: .plan)
                            if let ctx = card.planContext {
                                Text(
                                    FitBar.planText(
                                        MemoryPlan(memory), context: ModelsFormat.context(ctx))
                                )
                                .lowFont(.small, tabular: true)
                                .foregroundStyle(look.color(.textMuted))
                                .lineLimit(1)
                                .accessibilityHidden(true)
                            }
                        }
                    }
                }
                if let warning = card.warning {
                    Banner(warning, kind: .warning)
                }
                if !card.measured.isEmpty {
                    facts
                }
                Spacer(minLength: 0)
                buttons
            }
            .padding(Tokens.Space.sp16)
            .frame(maxHeight: .infinity, alignment: .top)
        }
        .contentShape(Rectangle())
        .onTapGesture {
            if card.menu.contains(.details) { perform(.details) }
        }
        .accessibility(ModelsOutline.cardGroup(card), grouping: .contain)
    }

    private var titleRow: some View {
        HStack(spacing: Tokens.Space.sp8) {
            Text(card.id)
                .lowFont(.subheading)
                .foregroundStyle(look.color(.textStrong))
                .lineLimit(1)
                .truncationMode(.middle)
                .help(card.id)
                .accessibilityHidden(true)
            Spacer(minLength: Tokens.Space.sp8)
            Group {
                switch card.state {
                case .running:
                    Chip(ModelsWords.running, variant: .ok, mark: .glyph(.ringDot))
                case .loading:
                    Chip(ModelsWords.loading, variant: .accent, mark: .glyph(.halfRing))
                case .failed(let reason):
                    Chip(ModelsWords.couldNotLoad, variant: .err).help(reason)
                case .stopped:
                    Chip.fit(FitVerdict(card.fit))
                }
            }
            .fixedSize()
            .accessibilityHidden(true)
        }
        .frame(minHeight: look.scaled(ModelsLayout.titleRow))
    }

    /// The file in `code_small` and the facts, then "default" for the default model:
    /// "1.9 GB on disk · port 41231 · 32K context · default".
    private var metaRow: some View {
        var line = AttributedString()
        if let file = card.file {
            var name = AttributedString(file)
            name.font = look.font(.codeSmall)
            line += name
            if !card.facts.isEmpty { line += AttributedString(" · ") }
        }
        line += AttributedString(card.facts)
        if card.isDefault {
            line += AttributedString(line.characters.isEmpty ? "default" : " · default")
        }
        return Text(line)
            .lowFont(.small)
            .foregroundStyle(look.color(.textMuted))
            .lineLimit(1)
            .truncationMode(.middle)
            .help(card.path ?? "")
            .accessibilityHidden(true)
    }

    /// "Input 118 tok/s", "Output 12.4 tok/s", "Sessions 2 · 1 waiting": each a label in
    /// `micro` `text_muted` over its value in `ui_medium`, wrapping as the card narrows.
    private var facts: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
            Rectangle().fill(look.color(.borderSubtle)).frame(height: 1)
            FlowLayout(spacing: Tokens.Space.sp16, lineSpacing: Tokens.Space.sp8) {
                ForEach(card.measured, id: \.label) { fact in
                    VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                        Text(fact.label).lowFont(.micro).foregroundStyle(look.color(.textMuted))
                        Text(fact.value).lowFont(.uiMedium).foregroundStyle(look.color(.text))
                    }
                    .fixedSize()
                }
            }
        }
        .accessibilityHidden(true)
    }

    /// The one button at the left, the `more` menu at the right.
    private var buttons: some View {
        HStack(spacing: Tokens.Space.sp6) {
            ForEach(card.actions, id: \.self) { action in
                button(action)
            }
            Spacer(minLength: Tokens.Space.sp8)
            if !card.menu.isEmpty {
                IconButton(.more, name: A11y.moreActions, size: .small, menu: menu)
            }
        }
    }

    /// The `more` menu: Benchmark (with the spinner's words while it measures), Make
    /// default, Details, and Remove… last after a line.
    private var menu: [MenuEntry] {
        var entries: [MenuEntry] = []
        for action in card.menu {
            switch action {
            case .remove:
                if !entries.isEmpty { entries.append(.separator) }
                entries.append(
                    .item(MenuItem(action.label, isDestructive: true) { perform(action) }))
            case .benchmark:
                entries.append(
                    .item(
                        MenuItem(
                            action.label,
                            detail: card.benchmarking ? ModelsWords.measuring : nil,
                            isEnabled: !card.benchmarking
                        ) { perform(action) }))
            default:
                entries.append(.item(MenuItem(action.label) { perform(action) }))
            }
        }
        return entries
    }

    @ViewBuilder private func button(_ action: ModelsModel.Card.Action) -> some View {
        switch action {
        case .run:
            LowButton(action.label, variant: .primary, size: .small, icon: .play, isLoading: isBusy)
            {
                perform(action)
            }
        case .stop, .cancel:
            LowButton(action.label, size: .small, isLoading: isBusy) { perform(action) }
        case .tryAgain:
            LowButton(action.label, size: .small, isLoading: isBusy) { perform(action) }
        case .details, .makeDefault, .benchmark, .remove:
            LowButton(action.label, size: .small) { perform(action) }
        }
    }
}
