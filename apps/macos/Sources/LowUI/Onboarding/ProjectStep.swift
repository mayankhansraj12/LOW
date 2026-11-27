import LowModels
import LowProtocol
import SwiftUI

/// Step 3 (ui-spec 6.3): "Open a project". A drop area with "Choose a folder…"; the
/// folders found from the terminal, each with a checkbox; and how much LOW asks before
/// acting, as three stacked radio cards. "Start" is enabled once a folder is chosen or
/// ticked.
struct ProjectStepView: View {
    let model: OnboardingModel
    @State private var isTargeted = false
    @Environment(\.look) private var look

    static let title = "Open a project"
    static let line = "LOW works inside one folder at a time."
    static let drop = "or drop a folder here"
    static let foundNote = "Folders where you have run low"
    static let modes = "How much should LOW ask before acting?"

    private var step: OnboardingModel.ProjectStep { model.project }

    var body: some View {
        OnboardingColumn {
            StepHead(title: ProjectStepView.title, line: ProjectStepView.line)
            Group {
                dropArea
                if !step.found.isEmpty {
                    SectionHead(
                        title: OnboardingNames.foundFolders, note: ProjectStepView.foundNote)
                    found
                }
                SectionHead(title: ProjectStepView.modes)
                RadioCardGroup(
                    A11y.permissionMode,
                    selection: Binding(get: { step.mode }, set: { step.choose($0) }),
                    options: OnboardingModel.ProjectStep.modes.map {
                        .init($0.mode, $0.title, detail: $0.detail, tag: $0.tag)
                    },
                    layout: .stack)
            }
            // Nothing changes under Start while it saves.
            .disabled(model.isSaving)
            if let error = model.error {
                ErrorLine(text: error)
            }
        }
    }

    /// A card 96 high with a 1 pt dashed `border_strong` outline: the `folder` icon, a
    /// primary "Choose a folder…", and "or drop a folder here", or the folder chosen.
    private var dropArea: some View {
        let shape = RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
        return HStack(spacing: Tokens.Space.sp12) {
            LowIcon(.folder, size: .large).foregroundStyle(look.color(.textMuted))
            LowButton("Choose a folder…", variant: .primary) {
                Task { await step.chooseFolder() }
            }
            if let path = step.folderPath {
                Text(path)
                    .lowFont(.codeSmall)
                    .foregroundStyle(look.color(.text))
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(path)
            } else {
                Text(ProjectStepView.drop).lowFont(.ui).foregroundStyle(look.color(.textMuted))
            }
        }
        .padding(.horizontal, Tokens.Space.sp16)
        .frame(maxWidth: .infinity, minHeight: OnboardingMetrics.dropArea)
        .background {
            shape.fill(look.color(.surface))
            if isTargeted { shape.fill(look.layer(.accentSoft)) }
        }
        .overlay {
            shape.strokeBorder(
                look.color(isTargeted ? .accent : .borderStrong),
                style: StrokeStyle(lineWidth: Tokens.Stroke.hairline, dash: OnboardingMetrics.dash))
        }
        .dropDestination(for: URL.self) { urls, _ in
            step.drop(urls)
        } isTargeted: {
            isTargeted = $0
        }
    }

    /// Rows 40 high: a checkbox, the folder's name, its path in `code_small` `text_muted`,
    /// and when it was last used at the right.
    private var found: some View {
        Card {
            ForEach(Array(step.found.enumerated()), id: \.element.id) { index, project in
                if index > 0 { CardDivider() }
                let ticked = step.ticked.contains(project.id)
                ListRow(action: { step.toggle(project.id) }) {
                    Checkbox(
                        project.name,
                        isOn: Binding(get: { ticked }, set: { _ in step.toggle(project.id) }),
                        labelHidden: true)
                    Text(project.name)
                        .lowFont(.uiMedium)
                        .foregroundStyle(look.color(.text))
                        .lineLimit(1)
                        .frame(width: OnboardingMetrics.nameColumn, alignment: .leading)
                    Text(step.path(of: project))
                        .lowFont(.codeSmall)
                        .foregroundStyle(look.color(.textMuted))
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Text(step.lastUsed(project))
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                }
                .accessibility(
                    A11yDescriptor(
                        .checkbox, project.name,
                        value: "\(step.path(of: project)), \(step.lastUsed(project))",
                        state: ticked ? .checked : []))
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(OnboardingNames.foundFolders)
    }
}
