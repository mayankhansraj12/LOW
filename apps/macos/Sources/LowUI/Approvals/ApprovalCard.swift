import LowModels
import LowProtocol
import SwiftUI

/// The shell of the cards that wait for the user (5.21): radius `r.lg`, the `raised` fill
/// with the `overlay` shadow and no outline (the one thing that needs the user is the one
/// lifted thing; where shadows are off, a 1 pt `border_strong` outline stands in); a
/// header 40 high with side padding 12; the parts below it separated by `border_subtle`
/// lines. Its only ring is its own focus ring.
struct ApprovalShell<Header: View, Content: View>: View {
    /// Above the header, in `small` and `text_muted`: which sub-agent asks.
    var from: String?
    /// The from-line is a link: it shows that sub-agent in the Agents tab
    /// (plan-parallel-agents 4.7).
    var showFrom: (() -> Void)?
    let header: Header
    let content: Content
    @Environment(\.look) private var look

    init(
        from: String? = nil, showFrom: (() -> Void)? = nil, @ViewBuilder header: () -> Header,
        @ViewBuilder content: () -> Content
    ) {
        self.from = from
        self.showFrom = showFrom
        self.header = header()
        self.content = content()
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Tokens.Radius.lg, style: .continuous)
        let shadow = Tokens.Elevation.overlay
        VStack(alignment: .leading, spacing: 0) {
            if let from {
                Group {
                    if let showFrom {
                        FromLink(text: from, action: showFrom)
                    } else {
                        Text(from)
                            .lowFont(.small)
                            .foregroundStyle(look.color(.textMuted))
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                }
                .padding(.horizontal, Tokens.Space.sp12)
                .padding(.top, Tokens.Space.sp8)
            }
            HStack(spacing: Tokens.Space.sp8) { header }
                .padding(.horizontal, Tokens.Space.sp12)
                .frame(minHeight: look.scaled(40))
            content
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        // The content is clipped to the card; the shadow, outside it, is not.
        .clipShape(shape)
        .background {
            shape.fill(look.color(.raised))
                .shadow(
                    color: look.shadows ? look.layer(.shadow) : .clear, radius: shadow.blur / 2,
                    x: shadow.x, y: shadow.y)
        }
        .overlay {
            if !look.shadows {
                shape.strokeBorder(look.color(.borderStrong), lineWidth: Tokens.Stroke.hairline)
            }
        }
    }
}

/// The from-line as a link (plan-parallel-agents 4.7): `small` in `text_muted`, `text`
/// and underlined under the pointer; a click shows the sub-agent in the Agents tab.
struct FromLink: View {
    let text: String
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            Interactive { state in
                Text(text)
                    .lowFont(.small)
                    .underline(state.isHovered)
                    .foregroundStyle(look.color(state.isHovered ? .text : .textMuted))
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .focusRing(state.isFocused, corner: Tokens.Radius.xs)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .help(AgentWordsText.showInAgents)
        .accessibility(A11yDescriptor(.button, text))
    }
}

/// The queue's badge as a button (plan-parallel-agents 4.7): "2 more waiting" in the
/// warning badge, named "Next request"; a click shows the next request without answering
/// this one (`]` with focus on the card, `[` the one before).
struct NextRequestBadge: View {
    let more: Int
    let action: () -> Void

    static func label(_ more: Int) -> String { "\(more) more waiting" }

    var body: some View {
        Button(action: action) {
            Interactive { state in
                Badge(NextRequestBadge.label(more), variant: .warning)
                    .brightness(state.isHovered ? -0.04 : 0)
                    .focusRing(state.isFocused, corner: Tokens.Radius.xs)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .help("\(A11y.nextRequest) (])")
        .accessibility(
            A11yDescriptor(.button, A11y.nextRequest, value: NextRequestBadge.label(more)))
    }
}

/// A `border_subtle` line between the parts of a card.
struct ApprovalRule: View {
    @Environment(\.look) private var look

    var body: some View {
        Rectangle()
            .fill(look.color(.borderSubtle))
            .frame(height: Tokens.Stroke.hairline)
            .accessibilityHidden(true)
    }
}

/// The approval card (5.21): the question built from the request's title, with the path or
/// command in the mono font and the line counts of an edit; a strip per risk; the preview
/// by its kind; and the actions: Allow once, the default "for this session" scope in words
/// with a menu of the request's other scopes (none, and a line saying why, when only once
/// is offered), Deny…, and Stop turn at the right. The buttons flow onto as many rows as
/// they need; only Allow once carries a keycap.
struct ApprovalCard: View {
    let approval: PendingView.Approval
    let model: ApprovalsModel
    @Environment(\.look) private var look

    var body: some View {
        ApprovalShell(
            from: approval.fromLine,
            showFrom: approval.call == nil ? nil : { model.showAgent() }
        ) {
            LowIcon(.shield).foregroundStyle(look.color(.warning))
            ApprovalTitle(prompt: approval.prompt)
            Spacer(minLength: Tokens.Space.sp8)
            if approval.previewKind == .diff {
                let counts = DiffNumbering.counts(approval.preview)
                HStack(spacing: Tokens.Space.sp6) {
                    Text("+\(counts.added)").foregroundStyle(look.color(.diffAdd))
                    Text("\u{2212}\(counts.removed)").foregroundStyle(look.color(.diffDel))
                }
                .lowFont(.small, tabular: true)
                .fixedSize()
            }
            if model.moreWaiting > 0 {
                NextRequestBadge(more: model.moreWaiting) { model.step(forward: true) }
            }
        } content: {
            ApprovalRule()
            ForEach(approval.risk, id: \.self) { risk in
                RiskStrip(text: risk)
            }
            if let why = ApprovalScopes(approval).whyLine {
                // Why only "once" (5.21), or how long a session grant can last.
                Text(why)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .padding(.horizontal, Tokens.Space.sp12)
                    .padding(.vertical, Tokens.Space.sp6)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            ApprovalPreview(approval: approval, cwd: model.cwd)
            ApprovalRule()
            if model.denyFormOpen {
                DenyForm(model: model, placeholder: "What should LOW do instead? Optional.")
                    .padding(.horizontal, Tokens.Space.sp12)
                    .frame(height: look.scaled(48))
            } else {
                ApprovalActions(stop: stopButton) {
                    actionButton("Allow once", .allowOnce, variant: .primary, keycap: .allowOnce)
                    if !ApprovalScopes(approval).onlyOnce {
                        SessionScopeButton(approval: approval, model: model)
                    }
                    actionButton("Deny…", .openDeny, name: A11y.deny) { model.openDenyForm() }
                }
                .padding(.horizontal, Tokens.Space.sp12)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(A11y.approvalCard(approval.title)))
    }

    private var stopButton: some View {
        StopTurnButton(isLoading: model.answering == .stop) { model.perform(.stop) }
            .disabled(model.answering != nil && model.answering != .stop)
    }

    /// A button of the actions row: disabled while an answer waits for the engine, the
    /// spinner on the one that was clicked.
    private func actionButton(
        _ title: String, _ action: ApprovalAction, variant: ButtonVariant = .secondary,
        keycap: KeyAction? = nil, name: String? = nil, run: (() -> Void)? = nil
    ) -> some View {
        let loading = model.answering == action
        return LowButton(title, variant: variant, keycap: keycap, isLoading: loading) {
            if let run { run() } else { model.perform(action) }
        }
        .disabled(model.answering != nil && !loading)
        .accessibilityLabel(Text(name ?? title))
    }
}

/// The card's question: `subheading` in `text_strong`, the path, command or host in the mono
/// font.
struct ApprovalTitle: View {
    let prompt: ApprovalPrompt
    @Environment(\.look) private var look

    var body: some View {
        let mono = Font.system(
            size: look.fontSize(.code), weight: .semibold, design: .monospaced)
        (Text(prompt.lead) + Text(prompt.mono).font(mono) + Text(prompt.trail))
            .lowFont(.subheading)
            .foregroundStyle(look.color(.textStrong))
            .lineLimit(1)
            .truncationMode(.middle)
            .help(prompt.text)
    }
}

/// One risk of a call (5.21): fill `warning_soft`, padding 8 x 12, the `alert` icon 14 in
/// `warning`, the text in `small` and `text`.
struct RiskStrip: View {
    let text: String
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp8) {
            LowIcon(.alert, size: .small).foregroundStyle(look.color(.warning))
            Text(text)
                .lowFont(.small)
                .foregroundStyle(look.color(.text))
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.vertical, Tokens.Space.sp8)
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(look.layer(.warningSoft))
        .accessibilityElement(children: .combine)
    }
}

/// The preview, by its kind (5.21). A diff: the diff view with two number columns, at most
/// 18 lines high, then it scrolls. A command: the command in `code` after a `$` in
/// `text_muted`, wrapping, padded 10 x 12, and under it the folder it runs in. Text: `body`,
/// at most 12 lines, then it scrolls.
struct ApprovalPreview: View {
    let approval: PendingView.Approval
    let cwd: String
    @Environment(\.look) private var look

    var body: some View {
        switch approval.previewKind {
        case .diff:
            DiffView(
                lines: approval.preview, path: ApprovalPrompt.of(title: approval.title).mono,
                maxVisibleLines: Tokens.Limits.approvalDiffLines)
        case .command:
            VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
                HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp8) {
                    Text("$").foregroundStyle(look.color(.textMuted))
                    Text(approval.preview.map(\.t).joined(separator: "\n"))
                        .foregroundStyle(look.color(.code))
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                }
                .lowFont(.code)
                if !cwd.isEmpty {
                    Text(cwd).lowFont(.small).foregroundStyle(look.color(.textMuted))
                        .lineLimit(1).truncationMode(.middle)
                }
            }
            .padding(.vertical, 10)
            .padding(.horizontal, Tokens.Space.sp12)
            .frame(maxWidth: .infinity, alignment: .leading)
        case .text, .unknown:
            PreviewText(
                text: approval.preview.map(\.t).joined(separator: "\n"),
                maxLines: Tokens.Limits.approvalTextLines)
        }
    }
}

/// Text in `body`, at most `maxLines` lines high, then it scrolls.
struct PreviewText: View {
    let text: String
    let maxLines: Int
    @Environment(\.look) private var look

    var body: some View {
        let lines = text.split(separator: "\n", omittingEmptySubsequences: false).count
        let content = Text(text)
            .lowFont(.body)
            .foregroundStyle(look.color(.text))
            .textSelection(.enabled)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.vertical, 10)
            .padding(.horizontal, Tokens.Space.sp12)
        if lines > maxLines {
            ScrollView(.vertical) { content }
                .frame(height: look.lineHeight(.body) * CGFloat(maxLines) + 20)
        } else {
            content
        }
    }
}

/// The second button (5.21, 3.1.2): the default "for this session" scope in words ("Allow
/// `cargo test` for this session"), with a menu of exactly the request's other scopes:
/// "This pattern: `bash(cargo test*)`", "Every bash command, this session", "This
/// pattern, for this project · saved to .low/settings.toml". A click on its label takes
/// the default; the chevron opens the menu.
struct SessionScopeButton: View {
    let approval: PendingView.Approval
    let model: ApprovalsModel
    @State private var isOpen = false
    @Environment(\.look) private var look

    /// The narrowest the button gets: below it, its label would say nothing.
    static let minWidth: CGFloat = 160

    static func menu(
        _ scopes: ApprovalScopes, projectRules: Bool,
        choose: @escaping @MainActor (ApprovalAction) -> Void
    ) -> [MenuEntry] {
        scopes.menu.filter { projectRules || $0.action != .allowProject }.map { entry in
            .item(MenuItem(entry.label, id: "\(entry.action)") { choose(entry.action) })
        }
    }

    var body: some View {
        let scopes = ApprovalScopes(approval)
        let busy = model.answering != nil
        let loading = [.allowSession, .allowTool, .allowProject].contains(model.answering)
        let label = scopes.button
        let entries = SessionScopeButton.menu(scopes, projectRules: model.projectRules) {
            [model] in model.perform($0)
        }
        Button {
            if entries.count > 1 {
                isOpen = true
            } else if let scope = scopes.sessionDefault {
                model.perform(scope)
            }
        } label: {
            HStack(spacing: Tokens.Space.sp6) {
                if loading { LowGlyph(.spinner, size: .large) }
                (Text(label.lead)
                    + Text(label.mono).font(
                        .system(
                            size: look.fontSize(.codeSmall), weight: .medium, design: .monospaced))
                    + Text(label.trail))
                    .lineLimit(1)
                    .truncationMode(.middle)
                if entries.count > 1 {
                    LowIcon(.chevronDown, size: .mini).foregroundStyle(look.color(.textMuted))
                }
            }
        }
        .lowButtonStyle(.secondary)
        .disabled(busy && !loading)
        .background {
            if isOpen {
                NativeMenuHost(entries: entries, above: false, look: look) { isOpen = false }
            }
        }
        .help(label.lead + label.mono + label.trail)
        .accessibility(
            A11yDescriptor(
                entries.count > 1 ? .menuButton : .button,
                A11y.allowForSession,
                value: scopes.rules.joined(separator: ", "), state: busy ? .disabled : [])
        )
        // Cut in its middle when the row is narrow, never under 160 (5.21).
        .layoutValue(key: ActionMinWidth.self, value: SessionScopeButton.minWidth)
    }
}

/// The actions (5.21): rows of 48, 8 apart, Stop turn at the right of the last row. The
/// buttons flow onto as many rows as they need; nothing is cut off or pushed out of the
/// card.
struct ApprovalActions<Stop: View, Buttons: View>: View {
    let stop: Stop
    let buttons: Buttons
    @Environment(\.look) private var look

    init(stop: Stop, @ViewBuilder buttons: () -> Buttons) {
        self.stop = stop
        self.buttons = buttons()
    }

    var body: some View {
        ActionsLayout(rowHeight: look.scaled(48), spacing: Tokens.Space.sp8) {
            buttons
            stop
        }
    }
}

/// The narrowest a button of the actions may be cut to; nil: never cut below its own width
/// unless the row itself is narrower.
struct ActionMinWidth: LayoutValueKey {
    static let defaultValue: CGFloat? = nil
}

/// Lays buttons out left to right, flowing onto a new row when the next does not fit; the
/// last sits at the right of its row. A button wider than the whole row is cut to it (but
/// not below its `ActionMinWidth`).
struct ActionsLayout: Layout {
    var rowHeight: CGFloat
    var spacing: CGFloat

    /// A button's natural width and the narrowest it may be cut to.
    struct Item: Equatable {
        var width: CGFloat
        var min: CGFloat?
    }

    /// Where each button goes, in a row `width` wide: its frame's x, width and row. The
    /// last item sits at the right of its row.
    static func flow(_ items: [Item], width: CGFloat, spacing: CGFloat)
        -> [(x: CGFloat, width: CGFloat, row: Int)]
    {
        var out: [(x: CGFloat, width: CGFloat, row: Int)] = []
        var x: CGFloat = 0
        var row = 0
        for (i, item) in items.enumerated() {
            let w = item.width <= width ? item.width : Swift.max(item.min ?? 0, width)
            if x > 0 && x + w > width {
                row += 1
                x = 0
            }
            let last = i == items.count - 1
            out.append((x: last ? Swift.max(x, width - w) : x, width: w, row: row))
            x += w + spacing
        }
        return out
    }

    private func items(_ subviews: Subviews) -> [Item] {
        subviews.map {
            Item(width: ceil($0.sizeThatFits(.unspecified).width), min: $0[ActionMinWidth.self])
        }
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let items = items(subviews)
        let natural = items.map(\.width).reduce(0, +) + spacing * CGFloat(max(0, items.count - 1))
        let width = proposal.width ?? natural
        let rows = (ActionsLayout.flow(items, width: width, spacing: spacing).last?.row ?? 0) + 1
        return CGSize(width: width, height: rowHeight * CGFloat(rows))
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        let spots = ActionsLayout.flow(items(subviews), width: bounds.width, spacing: spacing)
        for (subview, spot) in zip(subviews, spots) {
            let size = subview.sizeThatFits(ProposedViewSize(width: spot.width, height: nil))
            subview.place(
                at: CGPoint(
                    x: bounds.minX + spot.x,
                    y: bounds.minY + CGFloat(spot.row) * rowHeight + (rowHeight - size.height) / 2),
                proposal: ProposedViewSize(width: spot.width, height: size.height))
        }
    }
}

/// "Stop turn" on a waiting card (5.21): a ghost in `text_muted`, `error` on hover, never
/// red at rest. Its key (Esc) is in its tooltip; keycaps on a card are for its primary
/// action only.
struct StopTurnButton: View {
    var isLoading = false
    let action: () -> Void
    @State private var hovering = false
    @Environment(\.look) private var look
    @Environment(\.keymap) private var keymap
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        let chord = keymap.chord(.stopTurn)
        Button {
            if !isLoading { action() }
        } label: {
            HStack(spacing: Tokens.Space.sp6) {
                if isLoading { LowGlyph(.spinner, size: .large) }
                Text(A11y.stopTurn).lineLimit(1)
            }
            .foregroundStyle(
                look.color(
                    !isEnabled ? .textDisabled : hovering && !isLoading ? .error : .textMuted))
        }
        .lowButtonStyle(.ghost)
        .onHover { hovering = $0 }
        .help("\(A11y.stopTurn) (\(chord.display))")
        .accessibility(LowButton.descriptor(A11y.stopTurn, keycap: chord, isEnabled: isEnabled))
    }
}
