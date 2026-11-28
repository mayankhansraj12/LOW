import LowModels
import SwiftUI

/// The first sign-in that allows plan use (OpenAI's UI guidelines, plan 3.7), once per
/// account: "You're using your ChatGPT plan", what that means, and "Got it".
struct ChatGPTWelcomeDialog: View {
    let dismiss: () -> Void

    var body: some View {
        DialogShell(SignIn.firstTimeTitle, message: SignIn.firstTimeBody) {
            EmptyView()
        } actions: {
            LowButton(SignIn.firstTimeButton, variant: .primary, action: dismiss)
                .keyboardShortcut(.defaultAction)
        }
    }
}

extension View {
    /// Shows the first-time dialog as a sheet while `isShown` says so.
    func chatGPTWelcome(isShown: Bool, dismiss: @escaping () -> Void) -> some View {
        lowSheet(isPresented: Binding(get: { isShown }, set: { if !$0 { dismiss() } })) {
            ChatGPTWelcomeDialog(dismiss: dismiss)
        }
    }
}
