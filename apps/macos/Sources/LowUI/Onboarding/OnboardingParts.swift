import AppKit
import LowModels
import LowProtocol
import SwiftUI

/// The measurements of ui-spec 6.3 and its mockup that no token carries. Heights that grow
/// with the text go through `Look.scaled`.
enum OnboardingMetrics {
    /// The bottom band: 56 high, its buttons 12 below its line.
    static let bottomBand: CGFloat = 56
    /// The stepper: a circle 18 across per step, joined by lines 24 long.
    static let stepCircle: CGFloat = 18
    static let stepLine: CGFloat = 24
    /// The mark on the welcome step.
    static let welcomeMark: CGFloat = 40
    /// The columns at the right of a model row: size 56, fit 72, context 72.
    static let sizeColumn: CGFloat = 56
    static let fitColumn: CGFloat = 72
    static let contextColumn: CGFloat = 72
    /// A name column in a list row: the cloud providers, the folders found.
    static let nameColumn: CGFloat = 120
    /// The cloud model picker.
    static let modelPicker: CGFloat = 320
    /// The server form's API key column.
    static let serverKeyColumn: CGFloat = 240
    /// The context window field.
    static let contextField: CGFloat = 160
    /// The drop area of step 3, and its dashed outline.
    static let dropArea: CGFloat = 96
    static let dash: [CGFloat] = [4, 3]
    /// The gap the onboarding mockup puts under the head of a step (`.ob-head`).
    static let headGap: CGFloat = Tokens.Space.sp8
}

/// The names of groups that the mockup labels and 8.3 does not list.
enum OnboardingNames {
    static let source = "Where the model runs"
    static let provider = "Provider"
    static let server = "Server"
    static let foundFolders = "Found from the terminal"
    static let points = "What LOW does"
    static let otherField = "Hugging Face repository"
    static let addressField = "Server address"
    static let keyField = "API key"

    static func stepper(_ step: OnboardingModel.Step) -> String {
        "Step \(step.number) of \(OnboardingModel.Step.allCases.count)"
    }
}

/// The 640 column, centred, with the side gutter narrow windows need.
struct OnboardingColumn<Content: View>: View {
    let spacing: CGFloat
    let content: Content

    init(spacing: CGFloat = Tokens.Space.sp12, @ViewBuilder content: () -> Content) {
        self.spacing = spacing
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: spacing) {
            content
        }
        .frame(maxWidth: Tokens.Layout.onboardingColumn, alignment: .leading)
        .padding(.horizontal, Tokens.Layout.columnPadMin)
        .frame(maxWidth: .infinity)
    }
}

/// The head of a step: its title in `title` type and one line in `ui` `text_muted`.
struct StepHead: View {
    let title: String
    let line: String
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
            Text(title)
                .lowFont(.title)
                .foregroundStyle(look.color(.textStrong))
                .accessibilityAddTraits(.isHeader)
            Text(line).lowFont(.ui).foregroundStyle(look.color(.textMuted))
        }
        .padding(.bottom, OnboardingMetrics.headGap)
    }
}

/// A heading inside a step ("How much should LOW ask before acting?"), with an optional
/// note after it.
struct SectionHead: View {
    let title: String
    var note: String?
    @Environment(\.look) private var look

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp8) {
            Text(title)
                .lowFont(.subheading)
                .foregroundStyle(look.color(.textStrong))
                .accessibilityAddTraits(.isHeader)
            if let note {
                Text(note).lowFont(.small).foregroundStyle(look.color(.textMuted))
            }
        }
        .padding(.top, Tokens.Space.sp8)
    }
}

/// A field's label, as `LowField` draws it, for a control that is not a field.
struct FieldLabel: View {
    let text: String
    @Environment(\.look) private var look

    var body: some View {
        Text(text)
            .lowFont(.small, weight: .medium)
            .foregroundStyle(look.color(.text))
            .accessibilityHidden(true)
    }
}

/// What a check or a step came to, beside its button: a mark and a few words.
struct ResultLine: View {
    enum Tone {
        case working
        case good
        case bad
    }

    let text: String
    let tone: Tone
    @Environment(\.look) private var look

    var body: some View {
        HStack(alignment: .top, spacing: Tokens.Space.sp6) {
            Group {
                switch tone {
                case .working: Spinner()
                case .good: LowGlyph(.check).foregroundStyle(look.color(.success))
                case .bad: LowIcon(.error, size: .small)
                }
            }
            .frame(height: look.lineHeight(.ui))
            Text(text).lowFont(.ui).fixedSize(horizontal: false, vertical: true)
        }
        .foregroundStyle(look.color(tone == .bad ? .error : tone == .good ? .text : .textMuted))
        .accessibilityElement(children: .combine)
    }
}

/// Why something failed, in `error` under the part it belongs to.
struct ErrorLine: View {
    let text: String
    @Environment(\.look) private var look

    var body: some View {
        HStack(alignment: .top, spacing: Tokens.Space.sp6) {
            LowIcon(.error, size: .small).frame(height: look.lineHeight(.small))
            Text(text).lowFont(.small).fixedSize(horizontal: false, vertical: true)
        }
        .foregroundStyle(look.color(.error))
        .accessibility(A11yDescriptor(.alert, A11y.text(text)), grouping: .combine)
    }
}

/// A text link with the `external` icon ("Where do I get a key?"): `small`, `text_muted`,
/// underlined, with the hand pointer.
struct ExternalLink: View {
    let title: String
    let action: () -> Void
    @State private var pointing = false
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            HStack(spacing: Tokens.Space.sp4) {
                Text(title).underline()
                LowIcon(.external, size: .small)
            }
            .lowFont(.small)
            .foregroundStyle(look.color(.textMuted))
        }
        .buttonStyle(.plain)
        .onHover { inside in
            guard inside != pointing else { return }
            pointing = inside
            if inside { NSCursor.pointingHand.push() } else { NSCursor.pop() }
        }
        .onDisappear {
            if pointing { NSCursor.pop() }
            pointing = false
        }
        .accessibility(A11yDescriptor(.button, title))
    }
}

enum OnboardingLook {
    /// The fit chip for the host's verdict.
    static func verdict(_ fit: Fit) -> FitVerdict {
        switch fit {
        case .fits: .fits
        case .tight: .tight
        case .noFit: .tooBig
        case .unknown: .unknown
        }
    }

    /// The icon of a card of step 2.
    static func icon(_ source: OnboardingModel.Source) -> Icon {
        switch source {
        case .local: .laptop
        case .cloud: .cloud
        case .server: .server
        }
    }
}
