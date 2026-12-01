import Foundation
import LowClient
import LowProtocol

// What the terminal's settings round gave the apps too (plan-tui-settings, owner decision
// Q2): the store keys are kept in, named where the pages speak of it; "Forget
// confirmations" with how many projects have one; and the words of both.

extension SettingsModel {
    // MARK: - Where keys are kept

    /// Keys go to credentials.toml: `[secrets] store = "file"`, or `LOW_KEYCHAIN` turns the
    /// keychain off for the host this app starts.
    public var fileStore: Bool {
        string("secrets.store") == "file" || keychainOff
    }

    /// `LOW_KEYCHAIN` turns the keychain off for this run (`off`, `0`, `no`, `false` or
    /// `file`, as the host reads it): "Keep keys and sign-ins in" cannot change it.
    public var keychainOff: Bool {
        let off = ["off", "0", "no", "false", "file"]
        return system.value("LOW_KEYCHAIN").map { off.contains($0.lowercased()) } ?? false
    }

    /// What "Where keys are kept" says while `LOW_KEYCHAIN` decides.
    public static let keychainOffText =
        "LOW_KEYCHAIN=off is set: keys go to credentials.toml for this run."

    /// The question before the store changes, and what it means.
    public static func storeQuestion(_ store: JSONValue) -> String {
        store == "file" ? "Keep keys in a private file?" : "Keep keys in the system keychain?"
    }

    public static let storeDetail =
        "Keys and sign-ins saved in the keychain are not read any more. Add them again in "
        + "Providers. LOW never moves them for you."

    // MARK: - Lists of names and lines of text

    /// Add a name to a list of names (`agents.tools`); one already there is left as it is.
    public func addName(_ name: String, to key: String) async {
        let name = name.trimmingCharacters(in: .whitespaces)
        let names = list(key)
        guard !name.isEmpty, !names.contains(name) else { return }
        await set(key, .array((names + [name]).map(JSONValue.string)))
    }

    public func removeName(_ name: String, from key: String) async {
        await set(key, .array(list(key).filter { $0 != name }.map(JSONValue.string)))
    }

    /// Set a line of text (`app.editor`): an empty one takes the key out of config.toml,
    /// which means the row's placeholder.
    public func setText(_ text: String, for key: String) async {
        let text = text.trimmingCharacters(in: .whitespaces)
        guard text != (string(key) ?? "") else { return }
        await set(key, text.isEmpty ? .null : .string(text))
    }

    // MARK: - Forget confirmations

    /// The line of "Forget confirmations": in how many projects Allow everything is
    /// confirmed. Empty until the host said.
    public static func acksLine(_ count: Int?) -> String {
        switch count {
        case nil: ""
        case 0?: "Not confirmed in any project"
        case 1?: "Confirmed in 1 project"
        case let n?: "Confirmed in \(n) projects"
        }
    }

    /// The id search and the palette know the group by.
    public static let allowEverythingRow = "permissions.allow_all"

    /// The group's title, and its button.
    public static let allowEverything = "Allow everything"
    public static let forgetConfirmations = "Forget confirmations"
    /// The question "Forget confirmations" asks first, and what it means.
    public static let forgetQuestion = "Forget the confirmations?"
    public static let forgetDetail = "Allow everything will ask again in every project."
    /// Why the button is disabled at 0.
    public static let noProjectConfirmed = "No project is confirmed."

    /// Why "Forget confirmations" cannot run, when it cannot: no project is confirmed.
    public var forgetReason: String? {
        acks == 0 ? Self.noProjectConfirmed : nil
    }

    /// Ask the host how many projects have the confirmation (`permissions.acks`). An older
    /// host without the method: count the projects whose `permissions.allow_all_info` says
    /// they have one.
    public func loadAcks() async {
        do {
            acks = try await client.acksCount()
        } catch let error as LowError
            where error.kind == .unknownMethod || error.kind == .unsupported
        {
            var n = 0
            for project in projects {
                if (try? await client.allowAllInfo(project: project.id))?.acked == true { n += 1 }
            }
            acks = n
        } catch {
            acks = nil
        }
    }

    /// "Forget confirmations", once the user said so: every project asks again. A session
    /// in the mode stays in it.
    public func forgetConfirmations() async {
        guard !forgettingAcks else { return }
        forgettingAcks = true
        defer { forgettingAcks = false }
        writeError = nil
        do {
            try await client.forgetAcks()
        } catch {
            writeError = Self.message(error)
        }
        await loadAcks()
    }
}
