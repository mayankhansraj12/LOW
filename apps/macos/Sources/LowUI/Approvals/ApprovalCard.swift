import LowModels
import LowProtocol
import SwiftUI

/// The shell of the cards that wait for the user (5.21): radius `r.lg`, fill `surface`, a
/// 1 pt `border_strong` outline; a header 40 high with side padding 12; the parts below it
/// separated by `border_subtle` lines.
struct ApprovalShell<Header: View, Content: View>: View {
    /// Above the header, in `small` and `text_muted`: which sub-agent asks.
    var from: String?
    let header: Header
    let content: Content
    @Environment(\.look) private var look

    init(
        from: String? = nil, @ViewBuilder header: () -> Header,
        @ViewBuilder content: () -> Content
    ) {
        self.from = from
        self.header = header()
        self.content = content()
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Tokens.Radius.lg, style: .continuous)
        VStack(alignment: .leading, spacing: 0) {
            if let from {
                Text(from)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .padding(.horizontal, Tokens.Space.sp12)
                    .padding(.top, Tokens.Space.sp8)
            }
            HStack(spacing: Tokens.Space.sp8) { header }
                .padding(.horizontal, Tokens.Space.sp12)
                .frame(minHeight: look.scaled(40))
            content
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(shape.fill(look.color(.surface)))
        .clipShape(shape)
        .overlay(shape.strokeBorder(look.color(.borderStrong), lineWidth: Tokens.Stroke.hairline))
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
/// is offered), Deny…, and Stop turn at the right, which moves to a second row when the
/// card is narrower than 520.
struct ApprovalCard: View {
    let approval: PendingView.Approval
    let model: ApprovalsModel
    @Environment(\.look) private var look

    var body: some View {
        ApprovalShell(from: approval.fromLine) {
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
                Badge("\(model.moreWaiting) more waiting", variant: .warning)
            }
        } content: {
            ApprovalRule()
            ForEach(approval.risk, id: \.self) { risk in
                RiskStrip(text: risk)
            }
            if ApprovalScopes(approval).onlyOnce {
                // Only "once": the line says why (5.21).
                Text(ApprovalScopes(approval).onceLine)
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
        actionButton("Stop turn", .stop, variant: .danger, keycap: .stopTurn)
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
                scopes.offersRule ? A11y.allowForSession : A11y.allowTool(scopes.verb),
                value: scopes.rules.joined(separator: ", "), state: busy ? .disabled : []))
    }
}

/// The actions row: 48 high, 8 apart, Stop turn at the right; narrower than 520 (the
/// card's width), Stop turn moves to a second row.
struct ApprovalActions<Stop: View, Buttons: View>: View {
    let stop: Stop
    let buttons: Buttons
    @Environment(\.look) private var look

    init(stop: Stop, @ViewBuilder buttons: () -> Buttons) {
        self.stop = stop
        self.buttons = buttons()
    }

    var body: some View {
        ActionsLayout(
            rowHeight: look.scaled(48), spacing: Tokens.Space.sp8,
            wrapBelow: Tokens.Layout.approvalWrapBelow - 2 * Tokens.Space.sp12
        ) {
            buttons
            stop
        }
    }
}

/// Lays buttons out in a row, the last at the right; when narrower than `wrapBelow`, or
/// when they do not fit side by side, the last goes to a second row, still at the right.
struct ActionsLayout: Layout {
    var rowHeight: CGFloat
    var spacing: CGFloat
    var wrapBelow: CGFloat

    /// Stop turn goes to a second row: the row is narrow, or the buttons need more room.
    static func wraps(width: CGFloat, below: CGFloat, needed: CGFloat = 0) -> Bool {
        width < below || needed > width
    }

    /// The width of the buttons side by side.
    private func natural(_ subviews: Subviews) -> CGFloat {
        let widths = subviews.map { $0.sizeThatFits(.unspecified).width }
        return widths.reduce(0, +) + spacing * CGFloat(max(0, widths.count - 1))
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let needed = natural(subviews)
        let width = proposal.width ?? needed
        let rows: CGFloat =
            ActionsLayout.wraps(width: width, below: wrapBelow, needed: needed) ? 2 : 1
        return CGSize(width: width, height: rowHeight * rows)
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        guard let last = subviews.last else { return }
        let wraps = ActionsLayout.wraps(
            width: bounds.width, below: wrapBelow, needed: natural(subviews))
        var x = bounds.minX
        for subview in subviews.dropLast() {
            let size = subview.sizeThatFits(.unspecified)
            subview.place(
                at: CGPoint(x: x, y: bounds.minY + (rowHeight - size.height) / 2),
                proposal: ProposedViewSize(size))
            x += size.width + spacing
        }
        let size = last.sizeThatFits(.unspecified)
        let top = wraps ? bounds.minY + rowHeight : bounds.minY
        last.place(
            at: CGPoint(x: bounds.maxX - size.width, y: top + (rowHeight - size.height) / 2),
            proposal: ProposedViewSize(size))
    }
}
