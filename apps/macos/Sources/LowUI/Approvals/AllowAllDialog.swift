import LowModels
import LowProtocol
import SwiftUI

/// The Allow everything dialog (6.15, 4.3), asked the first time in a project: what the
/// mode does, what still holds (the sandbox, what still asks, what is still blocked), and
/// how long it lasts. Cancel is the default button; the scrim does not close it; Esc
/// cancels. "Allow everything" records the confirmation, then switches the session.
struct AllowAllDialog: View {
    let model: AllowAllModel
    let asking: AllowAllModel.Asking
    let project: String
    /// The session's own sandbox (`Status.sandbox`); `nil` from a host that does not say.
    let sandbox: SessionSandbox?
    let onError: (Error) -> Void
    @Environment(\.look) private var look
    @Environment(\.openSettings) private var openSettings

    var body: some View {
        let info = asking.info
        DialogShell(AllowAllWords.title(project: project), message: AllowAllWords.message) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
                switch AllowAllWords.sandbox(info, session: sandbox) {
                case .shield(let words):
                    line(.shield, .textMuted, words)
                case .warning(let words):
                    // Commands run unsandboxed or are refused: the first line is a warning
                    // strip.
                    HStack(alignment: .top, spacing: Tokens.Space.sp8) {
                        LowIcon(.alert, size: .small).foregroundStyle(look.color(.warning))
                            .lineBox(.small)
                        Text(words)
                            .lowFont(.small)
                            .foregroundStyle(look.color(.text))
                            .frame(maxWidth: .infinity, alignment: .leading)
                        LowButton(AllowAllWords.turnOnSandbox, variant: .secondary, size: .small) {
                            model.cancel()
                            openSettings()
                        }
                    }
                    .padding(.horizontal, Tokens.Space.sp12)
                    .padding(.vertical, Tokens.Space.sp8)
                    .background(
                        RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                            .fill(look.layer(.warningSoft)))
                }
                line(.alert, .warning, AllowAllWords.stillAsked(info))
                line(.error, .error, AllowAllWords.stillBlocked(info))
                Text(AllowAllWords.lasts)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .fixedSize(horizontal: false, vertical: true)
            }
        } actions: {
            LowButton("Cancel", variant: .primary) { model.cancel() }
                .keyboardShortcut(.defaultAction)
            LowButton(A11y.allowEverything, isLoading: model.confirming) {
                Task {
                    do {
                        try await model.confirm()
                    } catch {
                        onError(error)
                    }
                }
            }
        }
    }

    private func line(_ icon: Icon, _ role: ColorRole, _ text: String) -> some View {
        HStack(alignment: .top, spacing: Tokens.Space.sp8) {
            LowIcon(icon, size: .small).foregroundStyle(look.color(role)).lineBox(.small)
            Text(text)
                .lowFont(.small)
                .foregroundStyle(look.color(.text))
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

extension View {
    /// Shows the Allow everything dialog while `app.allowAll` asks.
    func allowAllDialog(_ app: AppModel) -> some View {
        modifier(AllowAllPresenter(app: app))
    }
}

private struct AllowAllPresenter: ViewModifier {
    let app: AppModel

    func body(content: Content) -> some View {
        let allowAll = app.allowAll
        content.lowSheet(
            isPresented: Binding(
                get: { allowAll.asking != nil },
                set: { if !$0 { allowAll.cancel() } })
        ) {
            if let asking = allowAll.asking {
                AllowAllDialog(
                    model: allowAll, asking: asking,
                    project: app.projects.first { $0.id == asking.project }?.name ?? "",
                    sandbox: app.sessions.model(for: asking.session)?.status.status?.sandbox
                ) { error in
                    app.toast("\(error)", level: .error)
                }
                .interactiveDismissDisabled()
                // Esc cancels, as Return does.
                .onExitCommand { allowAll.cancel() }
            }
        }
    }
}
