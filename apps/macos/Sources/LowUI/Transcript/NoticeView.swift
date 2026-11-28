import LowModels
import LowProtocol
import SwiftUI

/// A line from LOW itself (ui-spec 5.19), in `small`: information in `text_muted` with no
/// icon; a warning in `text` after an `alert` icon 14 in `warning`. An error is a block:
/// fill `error_soft`, radius `r.md`, padding 10 x 12, the `error` icon in `error`, the text
/// in `ui` and `text`, and under it "Copy details".
struct NoticeView: View {
    let model: TranscriptModel
    let cell: CellModel
    @Environment(\.look) private var look

    var body: some View {
        switch SignIn.usageNotice(cell.text) {
        case .limit?:
            UsageLimitCard { [model] in model.openUsage() }
        case .mention?:
            VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                notice
                LowButton(SignIn.manageUsage, size: .small, icon: .external) {
                    model.openUsage()
                }
            }
        case nil:
            notice
        }
    }

    private var notice: some View {
        Group {
            switch cell.level {
            case .error:
                HStack(alignment: .top, spacing: Tokens.Space.sp8) {
                    LowIcon(.error)
                        .foregroundStyle(look.color(.error))
                        .lineBox(.ui)
                    VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                        Text(cell.text)
                            .lowFont(.ui)
                            .foregroundStyle(look.color(.text))
                            .fixedSize(horizontal: false, vertical: true)
                            .textSelection(.enabled)
                        LowButton(TranscriptA11y.copyDetails, size: .small) {
                            model.copy(cell.text)
                        }
                    }
                    Spacer(minLength: 0)
                }
                .padding(.vertical, NoticeView.errorPadding)
                .padding(.horizontal, Tokens.Space.sp12)
                .background(
                    RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
                        .fill(look.layer(.errorSoft)))
            case .warn:
                HStack(alignment: .top, spacing: Tokens.Space.sp6) {
                    LowIcon(.alert, size: .small)
                        .foregroundStyle(look.color(.warning))
                        .lineBox(.small)
                    noticeText(.text)
                }
            case .info, .unknown, nil:
                noticeText(.textMuted)
            }
        }
        // An error keeps its button reachable.
        .accessibility(
            TranscriptA11y.notice(cell.level, cell.text),
            grouping: cell.level == .error ? .contain : .combine)
    }

    /// The error block's padding, 10 x 12 (5.19).
    static let errorPadding: CGFloat = 10

    private func noticeText(_ role: ColorRole) -> some View {
        Text(cell.text)
            .lowFont(.small)
            .foregroundStyle(look.color(role))
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
            .textSelection(.enabled)
    }
}

/// A ChatGPT plan's usage limit (OpenAI's UI guidelines, plan 3.7), as the compact card:
/// a "ChatGPT" header keeps the identity visible, then "Usage limit reached", the line
/// that sends the user to ChatGPT settings, and "Manage usage" as the primary and only
/// action (LOW sells no credits).
struct UsageLimitCard: View {
    let open: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Card(padded: true) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                Text("ChatGPT")
                    .lowFont(.micro)
                    .foregroundStyle(look.color(.textMuted))
                VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                    Text(SignIn.limitTitle)
                        .lowFont(.uiStrong)
                        .foregroundStyle(look.color(.text))
                    Text(SignIn.limitBody)
                        .lowFont(.ui)
                        .foregroundStyle(look.color(.textMuted))
                        .fixedSize(horizontal: false, vertical: true)
                }
                LowButton(SignIn.manageUsage, variant: .primary, size: .small, icon: .external) {
                    open()
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(SignIn.limitTitle))
    }
}

/// A divider (5.19): a label in `micro` `text_muted` between two `border_subtle` lines.
struct DividerView: View {
    let text: String
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp8) {
            line
            Text(text)
                .lowFont(.micro)
                .foregroundStyle(look.color(.textMuted))
                .lineLimit(1)
                .fixedSize()
            line
        }
        .accessibility(TranscriptA11y.divider(text), grouping: .combine)
    }

    private var line: some View {
        Rectangle().fill(look.color(.borderSubtle)).frame(height: Tokens.Stroke.hairline)
    }
}

/// The answer to `/context` or `/stats` (5.19): a card with a disclosure header 32 high
/// (the title in `ui_strong`) and the text in `code_small`, padded 10 x 12, scrolling
/// sideways. It starts open and closes when the next user message is sent.
struct ReportCard: View {
    let model: TranscriptModel
    let cell: CellModel
    @Environment(\.look) private var look

    /// The report without the line breaks that end it.
    static func trimmed(_ text: String) -> String {
        var text = Substring(text)
        while text.last?.isNewline == true { text = text.dropLast() }
        return String(text)
    }

    var body: some View {
        let open = model.isOpen(cell)
        let reach = TranscriptDisclosureRow<EmptyView>.reach
        Card {
            TranscriptDisclosureRow(
                TranscriptA11y.report(cell.title, isOpen: open), height: look.scaled(32),
                action: { model.toggle(cell) }
            ) {
                HStack(spacing: Tokens.Space.sp8) {
                    LowIcon(open ? .chevronDown : .chevronRight, size: .mini)
                        .foregroundStyle(look.color(.textMuted))
                    Text(cell.title)
                        .lowFont(.uiStrong)
                        .foregroundStyle(look.color(.text))
                        .lineLimit(1)
                }
                .padding(.horizontal, Tokens.Space.sp12 - reach)
            }
            .padding(.horizontal, reach)
            if open {
                CardDivider()
                SidewaysScroll {
                    Text(ReportCard.trimmed(cell.text))
                        .lowFont(.codeSmall)
                        .foregroundStyle(look.color(.text))
                        .fixedSize()
                        .textSelection(.enabled)
                        .padding(.vertical, NoticeView.errorPadding)
                        .padding(.horizontal, Tokens.Space.sp12)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
    }
}
