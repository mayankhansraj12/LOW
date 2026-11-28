import Foundation
import LowProtocol

/// Sign in with ChatGPT, as onboarding and Settings › Providers share it: the words the
/// plan fixes (plan-chatgpt-signin 3.7 and OpenAI's UI guidelines), the page a sign-in job
/// asks to open, and what an account row says. No token ever reaches the app: the host
/// keeps them, and `Account` holds none.
public enum SignIn {
    /// The provider id of the built-in ChatGPT slot.
    public static let provider = "chatgpt"

    /// The button that starts a sign-in. Text only until the approved ChatGPT mark exists.
    public static let button = "Continue with ChatGPT"
    public static let cardTitle = "Use your ChatGPT plan"
    public static let cardBody =
        "Complete eligible AI requests in LOW with usage included in your ChatGPT plan or "
        + "credits balance. LOW is free and adds no charge."
    /// While the browser is open (the host's own note for the job).
    public static let waiting = "Waiting for you to finish signing in in your browser"
    public static let openAgain = "Open the page again"
    /// Sign in again with a new registration (`fresh`).
    public static let registerAgain = "Register again"
    /// Ask for plan use again (`consent`).
    public static let enablePlanUse = "Enable ChatGPT plan usage"
    public static let signOut = "Sign out"

    /// The first sign-in that allows plan use (`first_time`), said once.
    public static let firstTimeTitle = "You're using your ChatGPT plan"
    public static let firstTimeBody =
        "Eligible AI requests in LOW use your ChatGPT plan. You can manage usage in ChatGPT "
        + "settings."

    /// Where plan usage is reviewed.
    public static let usageURL = URL(string: "https://chatgpt.com/settings/usage")!

    /// What to call an account: its label, else its email.
    public static func name(_ account: Account) -> String? {
        account.label ?? account.email
    }

    /// Signed in with plan use allowed: requests can go to the plan.
    public static func isReady(_ account: Account?) -> Bool {
        account?.state == .signedIn && account?.planUsage == true
    }

    /// The sign-in worked but does not allow plan use (the plan's words).
    public static func planUseOff(_ account: Account) -> String {
        "Signed in as \(name(account) ?? "this account"), but ChatGPT plan use isn't enabled "
            + "for LOW. Enable it, or use an API key."
    }

    /// The status line of an account row.
    public static func status(_ account: Account) -> String {
        let who = name(account)
        switch account.state {
        case .signedIn:
            guard let who else { return "Signed in" }
            return account.planUsage ? "Signed in as \(who)" : planUseOff(account)
        case .expired:
            return who.map { "Sign-in expired for \($0)" } ?? "Sign-in expired"
        case .signedOut:
            return who.map { "Signed out of \($0)" } ?? "Signed out"
        case .none:
            return "Not signed in"
        case .unknown:
            return "Sign-in state not known"
        }
    }

    /// The page a sign-in job asks the app to open (`open_url`), when it is what the
    /// protocol promises: plain HTTP on this computer's loopback address. Anything else is
    /// not opened.
    public static func page(_ openUrl: String?) -> URL? {
        guard let openUrl, let parts = URLComponents(string: openUrl), parts.scheme == "http",
            parts.host == "127.0.0.1", parts.user == nil, parts.password == nil
        else { return nil }
        return parts.url
    }
}
