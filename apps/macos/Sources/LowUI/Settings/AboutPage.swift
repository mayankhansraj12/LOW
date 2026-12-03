import LowModels
import LowProtocol
import SwiftUI

/// Settings › About (6.4): the mark and LOW, the version, "Check for updates" with what it
/// found, the licence, the links, the privacy line, and the licences of bundled components.
struct AboutPage: View {
    let model: SettingsModel
    @State private var licencesOpen = false
    @Environment(\.look) private var look

    /// One of the links, and the page it opens.
    struct Link: Hashable {
        let label: String
        let url: String
    }

    /// The links.
    static let links = [
        Link(label: "Documentation", url: repo + "/blob/main/docs/README.md"),
        Link(label: "Source", url: repo),
        Link(label: "Report a problem", url: repo + "/issues/new/choose"),
    ]

    /// LOW's repository.
    static let repo = "https://github.com/mayankhansraj12/LOW"
    /// What the disclosure holds: the app itself uses no packages besides the system's.
    static let licencesNote =
        "LOW for Mac uses no packages besides the system's frameworks. The components "
        + "bundled with the low program are not listed here yet."

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            HStack(spacing: Tokens.Space.sp8) {
                LowIcon(.logo, size: .large).foregroundStyle(look.color(.accent))
                Text("LOW").lowFont(.title).foregroundStyle(look.color(.textStrong))
            }
            if let version = model.info.hello?.version {
                Text("Version \(version)")
                    .lowFont(.ui)
                    .foregroundStyle(look.color(.textMuted))
                    .settingsHighlight(model.isHighlighted("about.version"))
                    .id("about.version")
            }
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                LowButton("Check for updates", icon: .refresh, isLoading: model.checkingUpdates) {
                    Task { await model.checkUpdates() }
                }
                .fixedSize()
                .disabled(
                    model.updatesDisabledReason != nil, reason: model.updatesDisabledReason)
                UpdateResult(model: model)
            }
            .settingsHighlight(model.isHighlighted("about.updates"))
            .id("about.updates")
            Chip(SettingsCatalog.license, variant: .quiet)
                .settingsHighlight(model.isHighlighted("about.license"))
                .id("about.license")
        }
        HStack(spacing: Tokens.Space.sp8) {
            ForEach(AboutPage.links, id: \.self) { link in
                LowButton(link.label, variant: .ghost, icon: .external) {
                    if let url = URL(string: link.url) { model.openLink(url) }
                }
                .help(link.url)
            }
        }
        .settingsHighlight(model.isHighlighted("about.links"))
        .id("about.links")
        Text(SettingsCatalog.privacy)
            .lowFont(.ui)
            .foregroundStyle(look.color(.textMuted))
            .fixedSize(horizontal: false, vertical: true)
            .settingsHighlight(model.isHighlighted("about.privacy"))
            .id("about.privacy")
        Disclosure(isExpanded: $licencesOpen, name: "Licences of bundled components") {
            Text("Licences of bundled components").lowFont(.ui)
        } content: {
            Text(AboutPage.licencesNote)
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
                .fixedSize(horizontal: false, vertical: true)
                .padding(.leading, Tokens.Space.sp20)
        }
        .settingsHighlight(model.isHighlighted("about.licences"))
        .id("about.licences")
    }
}
