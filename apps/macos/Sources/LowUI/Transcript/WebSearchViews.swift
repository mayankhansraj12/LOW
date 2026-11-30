import AppKit
import LowModels
import LowProtocol
import SwiftUI

// What a web search shows in the transcript (`low_view::search`): an opened search row's
// results as links with their domain, and the "Sources" row under an answer that cited
// pages. Links open in the browser through the transcript's `openURL`.

/// An opened search row's body: a link a result, its title (else its URL) in `small`
/// `accent`, and quieter beside it, its domain in `micro` `quiet`. It starts under the
/// row's name, as a tool card's output does.
struct SearchResults: View {
    let results: [WebSource]
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
            ForEach(Array(results.enumerated()), id: \.offset) { _, page in
                WebLink(url: page.url, help: page.url) { hovering in
                    HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp8) {
                        Text(WebSearchWords.title(page))
                            .lowFont(.small)
                            .foregroundStyle(look.color(hovering ? .accentHover : .accent))
                            .underline(hovering)
                            .lineLimit(1)
                            .truncationMode(.tail)
                        Text(WebSearchWords.domain(page.url))
                            .lowFont(.micro)
                            .foregroundStyle(look.color(.quiet))
                            .lineLimit(1)
                            .fixedSize()
                        Spacer(minLength: 0)
                    }
                    .frame(minHeight: look.scaled(22))
                }
                .accessibility(TranscriptA11y.webResult(page))
                .accessibilityAddTraits(.isLink)
            }
        }
        .padding(.top, Tokens.Space.sp6)
        .padding(.bottom, Tokens.Space.sp8)
        .padding(.leading, ToolCard.bodyLeading)
        .padding(.trailing, Tokens.Space.sp12)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The row under an answer that cited pages: "Sources" in `small` `text_muted`, then one
/// link a domain (its first page), in the order first cited, in `small` `text_muted`,
/// wrapping when they do not fit on one line. Quiet, like the answer's other foot.
struct SourcesRow: View {
    let sources: [WebSource]
    @Environment(\.look) private var look

    var body: some View {
        let domains = WebSearchWords.sourceDomains(sources)
        if !domains.isEmpty {
            HStack(alignment: .top, spacing: Tokens.Space.sp8) {
                Text(WebSearchWords.sources)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.quiet))
                    .fixedSize()
                    .accessibilityHidden(true)
                FlowLayout(spacing: Tokens.Space.sp12, lineSpacing: Tokens.Space.sp2) {
                    ForEach(domains, id: \.domain) { source in
                        WebLink(
                            url: source.page.url,
                            help: source.page.title.isEmpty ? source.page.url : source.page.title
                        ) { hovering in
                            Text(source.domain)
                                .lowFont(.small)
                                .foregroundStyle(look.color(hovering ? .text : .textMuted))
                                .underline(hovering)
                                .lineLimit(1)
                                .fixedSize()
                        }
                        .accessibility(TranscriptA11y.source(source.domain))
                        .accessibilityAddTraits(.isLink)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.top, Tokens.Space.sp6)
            .padding(.bottom, Tokens.Space.sp2)
            .accessibility(TranscriptA11y.sources, grouping: .contain)
        }
    }
}

/// A link to a page: a plain button with the hand pointer that opens `url` through the
/// environment's `openURL` (the transcript's, which hands it to the browser). The label is
/// told whether the pointer is over it.
struct WebLink<Label: View>: View {
    let url: String
    /// The tooltip: the page's address or title.
    let help: String
    @ViewBuilder let label: (Bool) -> Label
    @State private var hovering = false
    @Environment(\.openURL) private var openURL

    var body: some View {
        Button {
            if let target = URL(string: url) { openURL(target) }
        } label: {
            label(hovering).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .focusEffectDisabled()
        .help(help)
        .onHover { inside in
            guard inside != hovering else { return }
            hovering = inside
            if inside { NSCursor.pointingHand.push() } else { NSCursor.pop() }
        }
        .onDisappear {
            if hovering { NSCursor.pop() }
            hovering = false
        }
    }
}
