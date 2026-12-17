import Foundation
import LowClient
import LowProtocol

// The palette and the switcher from the app model's side: what they search, opening and
// closing the palette, and carrying out the choices that need only the host. The others
// (the shell's actions, settings, new sessions) go to the window that opened it.

extension AppModel {
    /// What the palette and the switcher search: the sidebar's sessions and projects, the
    /// session on screen, recent use, the slash commands and the steps' choices.
    public func paletteCatalog() -> PaletteCatalog {
        var listed: [PaletteSession] = []
        var seen = Set<SessionID>()
        for project in projects {
            // A session belongs to one project; the first listing wins.
            for row in sessionsByProject[project.id] ?? [] where seen.insert(row.id).inserted {
                listed.append(
                    PaletteSession(
                        id: row.id, title: row.title, project: project.id,
                        projectName: project.name, status: row.status, updated: row.updated))
            }
        }
        var catalog = PaletteCatalog(
            sessions: listed, projects: projects, current: selection,
            recent: SessionHistory.load(env.defaults),
            commands: selection.flatMap { sessions.model(for: $0)?.composer.commands }
                ?? env.info.commands)
        let status = selection.flatMap { sessions.model(for: $0)?.status.status }
        catalog.options[.mode] = PaletteOption.modes(
            auto: status?.autoAllowed ?? env.info.hello?.autoAllowed ?? false,
            current: status?.mode)
        catalog.options[.effort] = PaletteOption.efforts(for: status?.reasoningControl).map {
            var option = $0
            option.isCurrent =
                status.map { ($0.reasoning?.rawValue ?? "default") == option.value } ?? false
            return option
        }
        catalog.options[.theme] = PaletteOption.themes(
            PaletteOption.builtinThemes, current: env.info.theme.name)
        return catalog
    }

    /// Open the palette, or close it when it is open: the shortcut that opened it closes it.
    /// `handOff` gets the choices this model does not carry out itself (`perform`).
    public func togglePalette(handOff: @escaping @MainActor (PaletteItem.Target) -> Void) {
        if palette != nil {
            palette?.close()
        } else {
            openPalette(handOff: handOff)
        }
    }

    /// Open the palette over the current lists.
    public func openPalette(handOff: @escaping @MainActor (PaletteItem.Target) -> Void) {
        let model = PaletteModel(client: client, env: env)
        model.catalog = paletteCatalog()
        let theme = env.info.theme
        model.onClose = { [weak self] in self?.palette = nil }
        model.onPreview = { [weak self] name in self?.previewTheme(name, original: theme) }
        model.onChoose = { [weak self] target in
            guard let self else { return }
            Task {
                if await !self.perform(target) { handOff(target) }
            }
        }
        palette = model
        // The host's full list of themes: the built-in four, then the themes folder's.
        Task { [weak self, weak model] in
            guard let names = try? await self?.client.themes(), let self, let model,
                self.palette === model
            else { return }
            model.catalog.options[.theme] = PaletteOption.themes(names, current: theme.name)
        }
    }

    /// Close the palette without choosing.
    public func closePalette() {
        palette?.close()
    }

    /// Bring the open palette's sessions and projects up to date with the sidebar's lists,
    /// whose states and titles change while it is open.
    public func refreshPalette() {
        guard let palette else { return }
        let fresh = paletteCatalog()
        var catalog = palette.catalog
        catalog.sessions = fresh.sessions
        catalog.projects = fresh.projects
        palette.catalog = catalog
    }

    /// Carry out a choice that needs only the host: open a session, run a slash command in
    /// the session on screen (one that needs an argument is put in its composer), set its
    /// mode or effort, switch the theme. False for the rest, which the window carries out:
    /// actions, settings, projects, models and text sizes.
    @discardableResult
    public func perform(_ target: PaletteItem.Target) async -> Bool {
        switch target {
        case .session(let id):
            await select(id)
            return true
        case .command(let name):
            guard let composer = selection.flatMap({ sessions.model(for: $0)?.composer }) else {
                return false
            }
            let needsArgument = composer.commands.first { $0.name == name }?.args.hasPrefix("<")
            if needsArgument == true {
                composer.draft = name + " "
            } else {
                do {
                    try await composer.send(name)
                } catch {
                    toast("\(error)", level: .error)
                }
            }
            return true
        case .option(.mode, let value):
            guard let mode = PermissionMode(rawValue: value) else { return false }
            // Allow everything asks first: its dialog, once per project.
            if mode == .allowAll {
                await chooseAllowAll()
                return true
            }
            return await sendOp(.setMode(mode))
        case .option(.effort, let value):
            return await sendOp(.setReasoning(ReasoningLevel(rawValue: value)))
        case .option(.theme, let name):
            do {
                try await client.setPrefs(theme: name)
                env.info.theme = try await client.theme(named: name)
            } catch {
                toast("\(error)", level: .error)
            }
            return true
        case .action, .project, .setting, .option:
            return false
        }
    }

    private func sendOp(_ op: Op) async -> Bool {
        guard let selection else { return false }
        do {
            try await client.op(selection, op)
        } catch {
            toast("\(error)", level: .error)
        }
        return true
    }

    /// Show a theme while the palette moves through the themes; nil puts `original` back.
    private func previewTheme(_ name: String?, original: Theme) {
        guard let name else {
            env.info.theme = original
            return
        }
        Task { [weak self] in
            guard let theme = try? await self?.client.theme(named: name), let self,
                self.palette?.step == .theme, self.palette?.current?.target == .option(.theme, name)
            else { return }
            self.env.info.theme = theme
        }
    }
}
