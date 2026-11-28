import Foundation
import LowClient
import LowProtocol

// The buttons of the problems of 6.11 (`SessionProblems.swift`), carried out for the
// session on screen; and config.toml that does not read.

extension AppModel {
    /// The problem the session's status reports, while the session is open.
    public func sessionProblem(of id: SessionID) -> SessionProblem? {
        sessions.model(for: id)?.status.status?.problem
    }

    /// The error block at the end of the session's transcript, when its problem has one.
    public func problemBlock(for id: SessionID) -> ProblemBlock? {
        sessionProblem(of: id)?.block
    }

    /// Why a session's composer is disabled: the app's reason, or the folder is missing
    /// (6.11).
    public func composerUnavailable(for id: SessionID) -> String? {
        if let reason = composerUnavailable { return reason }
        if case .folderMissing(let path)? = sessionProblem(of: id) {
            return ProblemWords.folderMissing(path)
        }
        if let project = sidebar.project(of: id), sidebar.missing.contains(project),
            let p = sidebar.project(project)
        {
            return ProblemWords.folderMissing(p.path)
        }
        return nil
    }

    /// A problem's button, for a session (`nil`: the app's banner). "Open Providers" and
    /// the llama-server's "Locate…" need the views (Settings, a file panel): they do nothing
    /// here.
    public func perform(_ action: ProblemAction, for id: SessionID?) async {
        switch action {
        case .runModel(let local):
            await runModel(local)
        case .openModels:
            openModels(on: .installed)
        case .openCatalog:
            openModels(on: .catalog)
        case .chooseModel:
            await request(.chooseModel)
        case .continueTurn:
            guard let id, let model = sessions.model(for: id) else { return }
            do {
                try await model.composer.send(Self.continueText)
            } catch {
                toast("\(error)", level: .error)
            }
        case .howToInstall:
            env.clipboard.copy(OnboardingModel.LocalPath.installCommand)
            toast(Toast(id: 0, kind: .success, title: Self.copiedInstall))
        case .compact:
            guard let id else { return }
            sessions.model(for: id)?.askCompact()
        case .removeProject:
            guard let id, let project = sidebar.project(of: id) else { return }
            requestRemove(project)
        case .openConfig:
            openConfigFile()
        case .reloadConfig:
            await reloadConfig()
        case .locateProject:
            guard let id, let project = sidebar.project(of: id) else { return }
            await locateProject(project)
        case .changeLocalModel(let local, let setting, let value):
            await changeLocalModel(local, setting, value)
        case .openProviders, .locateServer:
            break
        }
    }

    /// The toast after "How to install" (12.5).
    public static let copiedInstall = "Copied the install command"

    /// What "Try again" sends after a turn lost its connection, as Continue after the step
    /// limit does (6.11).
    public static let continueText = "continue"

    /// "Open config.toml": the file, in the editor the system picks.
    public func openConfigFile() {
        let file =
            configProblem.map { ($0.file as NSString).expandingTildeInPath }
            ?? env.info.hello.map {
                ($0.paths.config as NSString).appendingPathComponent("config.toml")
            }
        guard let file else { return }
        env.urls.open(URL(fileURLWithPath: file))
    }

    /// "Reload": read config.toml again (`config.reload`). The banner goes when it reads,
    /// and says the new problem when it still does not.
    public func reloadConfig() async {
        do {
            configProblem = try await client.reloadConfig()
        } catch {
            toast("\(error)", level: .error)
        }
    }

    /// "Locate…" of a project whose folder is gone: the folder chooser, then the project
    /// moves there with its sessions (`projects.update` with a path). The host restarts its
    /// open sessions in the new folder.
    public func locateProject(_ id: ProjectID) async {
        guard let url = await env.folders.pickFolder(prompt: Self.locatePrompt) else { return }
        do {
            _ = try await client.relocateProject(id, to: url.path)
            await refreshProjects()
        } catch {
            toast(error)
        }
    }

    /// The folder chooser's button for "Locate…".
    public static let locatePrompt = "Locate"

    /// "Use 32K", "Use q8_0": write the local model's setting, then start it again, as
    /// "Try again" does.
    public func changeLocalModel(_ local: String, _ setting: LocalModelSetting, _ value: JSONValue)
        async
    {
        do {
            try await client.setLocalModel(local, setting, value)
        } catch {
            toast("Could not change \(local): \(error)", level: .error)
            return
        }
        await runModel(local)
    }

    /// "Locate…" in the llama.cpp-missing banner: use this llama-server, then look again.
    public func locateServer(at path: String) async {
        await models.locateServer(at: path)
        if let problem = models.problem { toast(problem, level: .error) }
    }
}
