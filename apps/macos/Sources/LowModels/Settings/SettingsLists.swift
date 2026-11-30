import Foundation
import LowClient
import LowProtocol

// The pages' lists: permission rules (each checked by the host's parser before it is added),
// the folders LOW may also write to, the memory files, and the projects.

extension SettingsModel {
    // MARK: Rules

    /// Add the rule typed into a rule card's field (`list` is `permissions.allow`, `.ask` or
    /// `.deny`). The host checks it first (`rules.check`): a rule that does not parse stays
    /// in the field, which shows the parser's message.
    public func addRule(to list: String) async {
        let rule = (ruleDrafts[list] ?? "").trimmingCharacters(in: .whitespaces)
        guard !rule.isEmpty else { return }
        let check: RuleCheck
        do {
            check = try await client.checkRule(rule)
        } catch {
            ruleErrors[list] = Self.message(error)
            return
        }
        guard check.ok else {
            ruleErrors[list] = check.error ?? "This rule does not parse."
            return
        }
        ruleErrors[list] = nil
        ruleDrafts[list] = ""
        let rules = self.list(list)
        guard !rules.contains(rule) else { return }
        await set(list, .array((rules + [rule]).map(JSONValue.string)))
    }

    /// The field's text changed: its error goes until the rule is added again.
    public func editRule(_ text: String, in list: String) {
        ruleDrafts[list] = text
        ruleErrors[list] = nil
    }

    /// A rule's `trash` button.
    public func removeRule(_ rule: String, from list: String) async {
        await set(list, .array(self.list(list).filter { $0 != rule }.map(JSONValue.string)))
    }

    // MARK: Folders

    /// "Add a folder…": the folder chooser, then `permissions.add_dirs`.
    public func addFolder() async {
        guard let url = await env.folders.pickFolder(prompt: "Add a folder") else { return }
        let folders = list("permissions.add_dirs")
        guard !folders.contains(url.path) else { return }
        await set("permissions.add_dirs", .array((folders + [url.path]).map(JSONValue.string)))
    }

    public func removeFolder(_ path: String) async {
        let folders = list("permissions.add_dirs").filter { $0 != path }
        await set("permissions.add_dirs", .array(folders.map(JSONValue.string)))
    }

    // MARK: Memory files

    /// Add the name typed under the memory files.
    public func addMemoryFile() async {
        let name = memoryFileDraft.trimmingCharacters(in: .whitespaces)
        guard !name.isEmpty else { return }
        memoryFileDraft = ""
        let files = list("memory.files")
        guard !files.contains(name) else { return }
        await set("memory.files", .array((files + [name]).map(JSONValue.string)))
    }

    public func removeMemoryFile(_ name: String) async {
        let files = list("memory.files").filter { $0 != name }
        await set("memory.files", .array(files.map(JSONValue.string)))
    }

    // MARK: Projects

    /// Re-read the projects, after `projects_changed`.
    public func refreshProjects() async {
        do {
            projects = try await client.projects()
            refreshSearch()
        } catch {
            writeError = Self.message(error)
        }
    }

    /// The project's folder is gone: the row shows the `alert` icon.
    public func isMissing(_ project: Project) -> Bool {
        !system.fileExists(project.path)
    }

    /// The "Trusted" toggle. Trusting asks first (4.3: trusting a project folder is one of
    /// the dialogs); not trusting applies at once.
    public func setTrusted(_ id: ProjectID, _ trusted: Bool) async {
        if trusted {
            confirmingTrust = id
        } else {
            await update(ProjectUpdate(id: id, trusted: false))
        }
    }

    /// The trust dialog's "Trust".
    public func confirmTrust() async {
        guard let id = confirmingTrust else { return }
        confirmingTrust = nil
        await update(ProjectUpdate(id: id, trusted: true))
    }

    /// The "Pinned" toggle.
    public func setPinned(_ id: ProjectID, _ pinned: Bool) async {
        await update(ProjectUpdate(id: id, pinned: pinned))
    }

    /// Double click on the name: rename in place.
    public func startRenaming(_ id: ProjectID) {
        renaming = id
        renameDraft = projects.first { $0.id == id }?.name ?? ""
    }

    /// Enter in the name's field. An empty name goes back to the folder's name.
    public func finishRenaming() async {
        guard let id = renaming else { return }
        renaming = nil
        let name = renameDraft.trimmingCharacters(in: .whitespaces)
        guard name != projects.first(where: { $0.id == id })?.name else { return }
        await update(ProjectUpdate(id: id, name: name))
    }

    public func cancelRenaming() {
        renaming = nil
    }

    /// "Remove from LOW": asks first (4.3).
    public func askToRemove(_ id: ProjectID) {
        confirmingRemoval = id
    }

    /// The removal dialog's "Remove". The folder and its files are not touched.
    public func confirmRemoval() async {
        guard let id = confirmingRemoval else { return }
        confirmingRemoval = nil
        writeError = nil
        do {
            try await client.removeProject(id)
            projects.removeAll { $0.id == id }
            refreshSearch()
        } catch {
            writeError = Self.message(error)
        }
    }

    /// "Add a project…": the folder chooser, then `projects.add`.
    public func addProject() async {
        guard let url = await env.folders.pickFolder(prompt: "Add a project") else { return }
        writeError = nil
        do {
            let project = try await client.addProject(path: url.path)
            if !projects.contains(where: { $0.id == project.id }) { projects.append(project) }
            refreshSearch()
        } catch {
            writeError = Self.message(error)
        }
    }

    /// "Locate…" of a project whose folder is gone: the folder chooser, then the project
    /// moves there with its sessions, pin and trust (`projects.update` with a path).
    public func locate(_ id: ProjectID) async {
        guard let url = await env.folders.pickFolder(prompt: AppModel.locatePrompt) else { return }
        writeError = nil
        do {
            let moved = try await client.relocateProject(id, to: url.path)
            if let i = projects.firstIndex(where: { $0.id == id }) { projects[i] = moved }
            refreshSearch()
        } catch {
            writeError = Self.message(error)
        }
    }

    /// "Show in the file manager".
    public func showInFileManager(_ id: ProjectID) {
        guard let project = projects.first(where: { $0.id == id }) else { return }
        openFolder(project.path)
    }

    /// Change a project (`projects.update`): shown at once, put back when it fails.
    func update(_ change: ProjectUpdate) async {
        guard let i = projects.firstIndex(where: { $0.id == change.id }) else { return }
        let before = projects[i]
        if let name = change.name, !name.isEmpty { projects[i].name = name }
        if let pinned = change.pinned { projects[i].pinned = pinned }
        if let trusted = change.trusted { projects[i].trusted = trusted }
        writeError = nil
        do {
            let updated = try await client.updateProject(change)
            if let i = projects.firstIndex(where: { $0.id == change.id }) { projects[i] = updated }
        } catch {
            if let i = projects.firstIndex(where: { $0.id == change.id }) { projects[i] = before }
            writeError = Self.message(error)
        }
    }
}

// MARK: Skills (F5-04)

extension SettingsModel {
    /// Settings › Context, "Skills": the skills LOW found for the window's project (and the
    /// user's own), asked once a window opens the page. A skill is on unless `[skills]
    /// disabled` names it.
    public func loadSkills() async {
        guard let list = try? await client.skills(project: activeProject()) else { return }
        if list != skills { skills = list }
    }

    /// A skill is offered to the model: `[skills] disabled` does not name it.
    public func skillEnabled(_ name: String) -> Bool {
        !list("skills.disabled").contains(name)
    }

    /// A skill's toggle: its name in or out of `[skills] disabled`.
    public func setSkill(_ name: String, enabled: Bool) async {
        var off = list("skills.disabled").filter { $0 != name }
        if !enabled { off.append(name) }
        await set("skills.disabled", off.isEmpty ? .null : .array(off.map { .string($0) }))
    }

    /// Where a skill comes from, as its row says it.
    public static func skillSource(_ s: SkillInfo) -> String {
        switch s.source {
        case .project: "This project"
        default: "Yours"
        }
    }
}
