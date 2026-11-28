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

    public static let firstTimeButton = "Got it"

    /// Beside the model picker while the session's model uses the plan.
    public static let badge = "Using ChatGPT plan"
    public static let manageUsage = "Manage usage"

    /// The usage-limit card (OpenAI's UI guidelines): Manage usage is its only action, as
    /// LOW sells no credits.
    public static let limitTitle = "Usage limit reached"
    public static let limitBody = "Review your plan or app limit in ChatGPT settings."

    /// "Add another ChatGPT account".
    public static let addAccount = "Add another ChatGPT account"
    public static let addAccountHelp =
        "A name for the account in config.toml, such as chatgpt-work. Requests use the account "
        + "of the model you choose; LOW never switches accounts by itself."

    /// Where plan usage is reviewed.
    public static let usageURL = URL(string: "https://chatgpt.com/settings/usage")!

    /// What a notice says about plan usage, from its text: the host words a usage limit as
    /// "Usage limit reached. Review your plan or app limit in ChatGPT settings: <url>", and
    /// any notice that names the usage page gets "Manage usage".
    public enum UsageNotice: Hashable, Sendable {
        case limit
        case mention
    }

    public static func usageNotice(_ text: String) -> UsageNotice? {
        guard text.contains(usageURL.absoluteString) else { return nil }
        return text.hasPrefix(limitTitle) ? .limit : .mention
    }

    /// Whether the model's provider (`chatgpt/<slug>`, or a slot of that type) is a
    /// ChatGPT account the host lists: its requests use the plan.
    public static func usesPlan(_ model: String, accounts: Set<String>) -> Bool {
        guard let slash = model.firstIndex(of: "/") else { return false }
        return accounts.contains(String(model[..<slash]))
    }

    /// The accounts whose models use the plan: those signed in with plan use allowed.
    public static func planAccounts(_ keys: [KeyStatus]) -> Set<String> {
        Set(keys.filter { isReady($0.account) }.map(\.provider))
    }

    /// The first-time sheet is shown once per account on this Mac, besides the host's own
    /// `first_time`: returns whether to show it now, and remembers that it was.
    @MainActor public static func welcomeOnce(_ result: SignInResult, defaults: any Defaults)
        -> Bool
    {
        guard result.firstTime else { return false }
        let who = "\(result.provider) \(name(result.account) ?? "")"
        var shown = defaults.value([String].self, forKey: welcomedKey) ?? []
        guard !shown.contains(who) else { return false }
        shown.append(who)
        defaults.setValue(shown, forKey: welcomedKey)
        return true
    }

    static let welcomedKey = "chatgpt.welcomed"

    /// A name for another ChatGPT account: letters, digits, `-` and `_`, not taken.
    public static func checkName(_ name: String, taken: Set<String>) -> String? {
        let name = name.trimmingCharacters(in: .whitespaces)
        if name.isEmpty { return "Type a name." }
        let allowed = name.unicodeScalars.allSatisfy {
            ($0.isASCII && ($0.properties.isAlphabetic || $0.properties.numericType != nil))
                || $0 == "-" || $0 == "_"
        }
        if !allowed { return "Use letters, digits, - and _ only." }
        if taken.contains(name) { return "\(name) is taken already." }
        return nil
    }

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
