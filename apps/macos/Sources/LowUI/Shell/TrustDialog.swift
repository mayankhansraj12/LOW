import LowModels
import LowProtocol
import SwiftUI

/// "Trust <folder>?" (ui-spec.md 4.3) before the first session of an undecided folder with
/// its own settings or commands, while `TrustModel.asking` names one. "Don't trust" is the
/// default and what Esc does; either answer goes to the host and the session opens.
struct TrustDialog: ViewModifier {
    let trust: TrustModel

    func body(content: Content) -> some View {
        content
            .confirmationDialog(
                trust.asking.map { TrustModel.title($0.name) } ?? "",
                isPresented: Binding(
                    get: { trust.asking != nil },
                    set: { if !$0 { trust.answer(false) } }),
                titleVisibility: .visible, presenting: trust.asking
            ) { _ in
                Button(TrustModel.trust) { trust.answer(true) }
                Button(TrustModel.dontTrust, role: .cancel) { trust.answer(false) }
                    .keyboardShortcut(.defaultAction)
            } message: { project in
                Text("\(project.path)\n\n\(TrustModel.message)")
            }
            // Asked only while a window can show the question.
            .onAppear { trust.canAsk = true }
            .onDisappear { trust.canAsk = false }
    }
}

extension View {
    /// Mount the trust dialog of `trust` here (once per window, over the workspace).
    public func trustDialog(_ trust: TrustModel) -> some View {
        modifier(TrustDialog(trust: trust))
    }
}
