import LowModels
import LowProtocol
import SwiftUI

/// The rewind dialog (ui-spec 6.10): the message's first line under the title, three radios,
/// "Files that will change" from the preview, what the rewind does, and "Cancel" (the
/// default) and "Rewind": a solid danger button when files change, a primary one when they
/// do not. During a turn "Rewind" is disabled, "Stop the turn first", with a ghost
/// "Stop turn" beside it.
public struct RewindDialog: View {
    let model: InspectorModel
    @Environment(\.look) private var look

    public init(model: InspectorModel) {
        self.model = model
    }

    /// The name of the radio group.
    static let choiceName = "Rewind"

    public var body: some View {
        if let state = model.rewind {
            DialogShell(RewindState.title, message: "\u{201C}\(state.message)\u{201D}") {
                VStack(alignment: .leading, spacing: Tokens.Space.sp16) {
                    RadioGroup(
                        RewindDialog.choiceName,
                        selection: Binding(get: { state.choice }, set: { model.chooseRewind($0) }),
                        options: RewindChoice.allCases.map { ($0, $0.label) })
                    if !state.previewFailed {
                        files(state)
                    }
                    // The preview's notes (plan-windows-shell 2.4): what commands it also
                    // undoes, what it stops and cannot put back.
                    if !state.lines.isEmpty {
                        VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
                            ForEach(state.lines, id: \.self) { line in
                                Text(line)
                                    .lowFont(.ui)
                                    .foregroundStyle(look.color(.textMuted))
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                    }
                    Text(state.note)
                        .lowFont(.ui)
                        .foregroundStyle(look.color(.textMuted))
                        .fixedSize(horizontal: false, vertical: true)
                }
            } actions: {
                LowButton("Cancel") { model.cancelRewind() }
                    .keyboardShortcut(.defaultAction)
                if model.busy {
                    LowButton(A11y.stopTurn, variant: .ghost) {
                        Task { await model.stopTurn() }
                    }
                }
                LowButton(RewindState.action, variant: state.changesFiles ? .dangerSolid : .primary)
                {
                    Task { await model.confirmRewind() }
                }
                .disabled(!model.canRewind, reason: RewindState.stopFirst)
            }
            .onExitCommand { model.cancelRewind() }
        }
    }

    private func files(_ state: RewindState) -> some View {
        let stays = !state.choice.files
        return VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
            Text(state.heading)
                .lowFont(.smallStrong)
                .foregroundStyle(look.color(stays ? .textDisabled : .textMuted))
                .accessibilityAddTraits(.isHeader)
            switch state.files {
            case nil:
                // Three skeleton rows once the answer has taken 150 ms.
                Skeleton(lines: 3)
            case let files? where files.isEmpty:
                Text(RewindState.noFiles)
                    .lowFont(.ui)
                    .foregroundStyle(look.color(stays ? .textDisabled : .textMuted))
            case let files?:
                ScrollView(.vertical) {
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(files) { file in row(file, enabled: !stays) }
                    }
                }
                .scrollBounceBehavior(.basedOnSize)
                .frame(height: look.scaled(28) * CGFloat(min(files.count, 6)))
            }
        }
    }

    private func row(_ file: ChangedFile, enabled: Bool) -> some View {
        HStack(spacing: Tokens.Space.sp8) {
            KindMark(created: file.created, isEnabled: enabled)
            PathText(path: file.path, isEnabled: enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(RevertConfirmation.outcome(file))
                .lowFont(.small)
                .foregroundStyle(look.color(enabled ? .textMuted : .textDisabled))
            if !file.created {
                HStack(spacing: Tokens.Space.sp6) {
                    ForEach(RewindState.counts(file), id: \.self) { count in
                        Text(count).foregroundStyle(
                            look.color(
                                enabled
                                    ? (count.hasPrefix("+") ? .diffAdd : .diffDel) : .textDisabled))
                    }
                }
                .lowFont(.codeSmall, weight: .medium)
            }
        }
        .frame(height: look.scaled(28))
        .accessibilityElement(children: .combine)
    }
}

extension View {
    /// Presents a session's rewind dialog (6.10) as a sheet while it is open. The session
    /// screen attaches it, so it shows whether or not the inspector is open.
    public func rewindDialog(_ model: InspectorModel) -> some View {
        lowSheet(
            isPresented: Binding(
                get: { model.rewind != nil }, set: { if !$0 { model.cancelRewind() } })
        ) {
            RewindDialog(model: model)
        }
    }
}
