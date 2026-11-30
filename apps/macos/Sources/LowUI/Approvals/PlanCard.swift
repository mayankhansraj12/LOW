import LowModels
import LowProtocol
import SwiftUI

/// The plan card (5.21): when the model leaves plan mode it asks to have its plan approved.
/// The approval card's shell with the `plan` icon in `accent` and "Plan ready"; the plan;
/// and "Approve and allow edits" (Mod+Enter, the one keycap), "Approve, ask before each
/// edit" (Mod+Shift+Enter, in its tooltip), "Keep planning…" (the deny form, "What should
/// change?") and "Stop turn". The plan comes as plain lines: the host does not send it as parsed markdown, so
/// it is drawn as text, at most 12 lines high, then it scrolls.
struct PlanCard: View {
    let approval: PendingView.Approval
    let model: ApprovalsModel
    @Environment(\.look) private var look
    @Environment(\.keymap) private var keymap

    var body: some View {
        ApprovalShell {
            LowIcon(.plan).foregroundStyle(look.color(.accent))
            Text("Plan ready")
                .lowFont(.subheading)
                .foregroundStyle(look.color(.textStrong))
                .accessibilityAddTraits(.isHeader)
            Spacer(minLength: Tokens.Space.sp8)
            if model.moreWaiting > 0 {
                Badge("\(model.moreWaiting) more waiting", variant: .warning)
            }
        } content: {
            ApprovalRule()
            PreviewText(
                text: approval.preview.map(\.t).joined(separator: "\n"),
                maxLines: Tokens.Limits.approvalTextLines)
            ApprovalRule()
            if model.denyFormOpen {
                DenyForm(model: model, placeholder: "What should change?")
                    .padding(.horizontal, Tokens.Space.sp12)
                    .frame(height: look.scaled(48))
            } else {
                ApprovalActions(
                    stop: StopTurnButton(isLoading: model.answering == .stop) {
                        model.perform(.stop)
                    }
                    .disabled(model.answering != nil && model.answering != .stop)
                ) {
                    button(
                        "Approve and allow edits", .allowSession, variant: .primary,
                        keycap: .allowOnce)
                    button("Approve, ask before each edit", .allowOnce)
                        .help(
                            "Approve, ask before each edit (\(keymap.chord(.allowAlways).display))")
                    button("Keep planning…", .openDeny) { model.openDenyForm() }
                }
                .padding(.horizontal, Tokens.Space.sp12)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(A11y.approvalCard(approval.title)))
    }

    private func button(
        _ title: String, _ action: ApprovalAction, variant: ButtonVariant = .secondary,
        keycap: KeyAction? = nil, run: (() -> Void)? = nil
    ) -> some View {
        let loading = model.answering == action
        return LowButton(title, variant: variant, keycap: keycap, isLoading: loading) {
            if let run { run() } else { model.perform(action) }
        }
        .disabled(model.answering != nil && !loading)
    }
}
