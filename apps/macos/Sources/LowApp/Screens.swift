import AppKit
import Foundation
import LowClient
import LowModels
import LowProtocol
import LowUI
import SwiftUI

// `LowApp --screens DIR`: the design review's captures of the Mac app (D14), as
// `research/screens/` was first made, under the same names, so each design round compares
// like with like.
//
// Each screen is the app on FakeHost replaying `tests/fixtures/ui/screens/<screen>.jsonl`
// (and `usage-summary.json` for Usage), set up as the user would, in a real titled window
// with the unified toolbar and no title, placed far off screen. It is drawn with
// `cacheDisplay` of the window's frame view at the screen's scale (2x on Retina) and
// written twice: `DIR/full/<name>.png` at full size, and `DIR/<name>.png` scaled to 900
// px on its long side. A tall screen (`-full`) is also cut into tiles of its window's
// height, `DIR/<name>-full-1.png` and on, each scaled the same way: each tile is its own
// part of the image (the first harness repeated the first).
//
// Nothing is read from or written to the user's settings: the window state lives in
// memory and the host is FakeHost. `DIR/index.txt` lists what was written.
// `LOW_SCREENS_ONLY=<part of a name>` captures only the shots whose names contain it.

@MainActor
enum Screens {
    /// The longest side of the scaled copies, in pixels.
    static let scaledSide: CGFloat = 900

    /// One capture.
    struct Shot {
        var name: String
        var size: CGSize
        /// Also write the whole tall render cut into tiles of this height, in points.
        var tile: CGFloat?
        /// The header band's fill, for a main window (the theme's `background`).
        var band: NSColor? = nil
        /// Put the screen up; returns the view to draw and whether it has the window's
        /// chrome (the main window) or is a panel on its own.
        var make: () async throws -> (AnyView, Bool)
    }

    static var ui: URL {
        Fixture.directory.deletingLastPathComponent().appendingPathComponent("ui")
    }

    /// Write every capture into `dir`; the exit code.
    static func run(into dir: URL) async -> Int32 {
        let full = dir.appendingPathComponent("full", isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: full, withIntermediateDirectories: true)
        } catch {
            FileHandle.standardError.write(Data("LowApp: cannot write to \(dir.path)\n".utf8))
            return 2
        }
        var written: [String] = []
        var failed = 0
        let only = ProcessInfo.processInfo.environment["LOW_SCREENS_ONLY"]
        for shot in shots() where only.map({ shot.name.contains($0) }) ?? true {
            do {
                let names = try await capture(shot, into: dir)
                written += names
                print("wrote \(names.joined(separator: ", "))")
            } catch {
                failed += 1
                FileHandle.standardError.write(Data("LowApp: \(shot.name): \(error)\n".utf8))
            }
        }
        let index = written.joined(separator: "\n") + "\n"
        try? index.write(
            to: dir.appendingPathComponent("index.txt"), atomically: true, encoding: .utf8)
        return failed == 0 ? 0 : 1
    }

    // MARK: The set

    static func shots() -> [Shot] {
        let window = CGSize(width: 1280, height: 860)
        var out: [Shot] = []
        func main(
            _ name: String, _ size: CGSize = window, tile: CGFloat? = nil,
            _ set: @escaping @MainActor (AppModel) async throws -> Void
        ) {
            let theme = name.hasPrefix("mac-light-") ? "low-light" : "low-dark"
            out.append(
                Shot(name: name, size: size, tile: tile, band: band(theme)) {
                    let app = try await workspace(theme: theme)
                    try await set(app)
                    app.windowResized(to: Double(size.width))
                    return (AnyView(RootView(model: app)), true)
                })
        }
        func panel(
            _ name: String, _ size: CGSize, tile: CGFloat? = nil,
            _ set: @escaping @MainActor (AppModel, InspectorModel) async throws -> Void
        ) {
            let theme = name.hasPrefix("mac-light-") ? "low-light" : "low-dark"
            out.append(
                Shot(name: name, size: size, tile: tile) {
                    let app = try await workspace(theme: theme)
                    let inspector = try inspector(of: app)
                    try await set(app, inspector)
                    let view = InspectorView(model: inspector)
                        .lowRoot(app.look).environment(\.keymap, app.keymap)
                        .preferredColorScheme(app.look.palette.dark ? .dark : .light)
                    return (AnyView(view), false)
                })
        }

        // 1. The workspace with the long chat.
        main("mac-workspace-chat") { $0.window.setInspector(false) }
        main("mac-workspace-chat-tall", CGSize(width: 1280, height: 1300)) {
            $0.window.setInspector(false)
        }
        main("mac-light-workspace-chat") { $0.window.setInspector(false) }
        // 2. Review in the window, and the tab alone.
        main("mac-workspace-review-1280") { try await review($0) }
        main("mac-light-workspace-review-1280") { try await review($0) }
        panel("mac-review-default", CGSize(width: 360, height: 860)) { try await review($0, $1) }
        panel("mac-review-default-full", CGSize(width: 360, height: 2300), tile: 860) {
            try await review($0, $1)
        }
        panel("mac-review-wide", CGSize(width: 640, height: 860)) { try await review($0, $1) }
        panel("mac-review-wide-full", CGSize(width: 640, height: 1900), tile: 860) {
            try await review($0, $1)
        }
        panel("mac-light-review-default", CGSize(width: 360, height: 860)) {
            try await review($0, $1)
        }
        main("mac-review-mode", CGSize(width: 1280, height: 860)) { app in
            try await review(app)
            try inspector(of: app).setReviewMode(true)
        }
        main("mac-review-mode-full", CGSize(width: 1280, height: 1500), tile: 860) { app in
            try await review(app)
            try inspector(of: app).setReviewMode(true)
        }
        // 3 and 4. Plan, Model and Context.
        for (name, tab) in [
            ("mac-plan-tab", InspectorTab.plan), ("mac-model-tab", .model),
            ("mac-context-tab", .context),
        ] {
            panel(name, CGSize(width: 360, height: 860)) { _, inspector in
                inspector.show(tab)
                await inspector.settle()
            }
        }
        main("mac-workspace-plan-1280") { app in
            app.window.setInspector(true)
            try inspector(of: app).show(.plan)
        }
        // 5. Usage.
        out.append(
            Shot(
                name: "mac-usage-overview", size: CGSize(width: 1280, height: 900),
                band: band("low-dark")
            ) {
                let app = try await usage()
                return (AnyView(RootView(model: app)), true)
            })
        // 6. The model manager.
        // The three views (plan-frontier 5.4), and a model's detail panel: Details on the
        // first card (the Library until MAC-MODELS draws the panel).
        for (name, tab) in [
            ("mac-models-library", ModelsModel.Tab.library),
            ("mac-models-activity", .activity), ("mac-models-discover", .discover),
            ("mac-light-models-library", .library), ("mac-models-detail", .library),
        ] {
            let theme = name.hasPrefix("mac-light-") ? "low-light" : "low-dark"
            out.append(
                Shot(name: name, size: window, band: band(theme)) {
                    let app = try await screen("models", theme: theme)
                    app.openModels(on: tab)
                    try? await app.models.load()
                    if name.hasSuffix("-detail"), let card = app.models.installedCards.first {
                        await app.models.perform(.details, on: card)
                    }
                    app.windowResized(to: 1280)
                    return (AnyView(RootView(model: app)), true)
                })
        }
        // 7. Settings.
        for (name, section) in [
            ("mac-settings-general", SettingsSection.general),
            ("mac-settings-providers", .providers), ("mac-settings-permissions", .permissions),
            ("mac-light-settings-general", .general),
        ] {
            out.append(
                Shot(name: name, size: CGSize(width: 900, height: 640)) {
                    let app = try await screen(
                        "settings-providers",
                        theme: name.hasPrefix("mac-light-") ? "low-light" : "low-dark")
                    // The recording has no `themes.list`; without it the page shows an
                    // error banner.
                    let host = try require(app.client as? FakeHost, "the fake host")
                    host.reply(
                        RPC.ThemesList.self,
                        with: ThemeList(names: ["low-dark", "low-light", "high-contrast", "mono"]))
                    app.settings.open(section)
                    await app.settings.load()
                    return (
                        AnyView(SettingsRoot(model: app).environment(\.keymap, app.keymap)), false
                    )
                })
        }
        // 8. Onboarding.
        out.append(
            Shot(name: "mac-onboarding-welcome", size: CGSize(width: 1200, height: 800)) {
                let app = try await screen("onboarding", theme: "low-dark")
                return (AnyView(RootView(model: app)), true)
            })
        // The question before a chat works in the home folder (docs/trust.md), as its
        // sheet shows it.
        out.append(
            Shot(name: "mac-broad-dialog", size: CGSize(width: 480, height: 220)) {
                let app = try await screen("workspace", theme: "low-dark")
                let home = Project(
                    id: "home", path: "/Users/demo", name: "demo", lastOpened: 0, broad: .home)
                let view = BroadDialogView(broad: app.broad, ask: .init(project: home, kind: .home))
                    .padding(Tokens.Space.sp20)
                    .lowRoot(app.look).environment(\.keymap, app.keymap)
                    .preferredColorScheme(.dark)
                return (AnyView(view), false)
            })
        // 9. The terminal view.
        out.append(
            Shot(name: "mac-terminal", size: window, band: band("low-dark")) {
                let app = try await screen("terminal", theme: "low-dark")
                if let id = app.selection { app.setView(.terminal, for: id) }
                app.windowResized(to: 1280)
                return (AnyView(RootView(model: app)), true)
            })
        // 10. The palette.
        out.append(
            Shot(name: "mac-palette", size: window, band: band("low-dark")) {
                let app = try await screen("palette", theme: "low-dark")
                app.openPalette { _ in }
                app.windowResized(to: 1280)
                return (AnyView(RootView(model: app)), true)
            })
        // 11. The finish round's chat (plan-finish FS-8): a new session, ready to type in
        // (no choice to make: LOW works the same for every task), the "Start a session in
        // api-server" state, and the composer with its queued row. The providers page is
        // `mac-settings-providers` above.
        main("mac-new-session") { app in
            app.window.setInspector(false)
            let id = try require(app.selection, "a session on screen")
            let session = try require(app.sessions.model(for: id), "its model")
            let status = try require(session.status.status, "its status")
            let empty = SessionState(
                id: id, cwd: session.cwd, totalCells: 0, cells: [], status: status)
            for part in session.parts { part.reset(empty) }
        }
        main("mac-start-session") { app in
            app.window.setInspector(false)
            await app.select(nil)
        }
        main("mac-composer-queued") { $0.window.setInspector(false) }
        // 12. Narrow and wide windows.
        // A window opened at 800 by a user the inspector has already opened for once:
        // one pane, the sidebar (4.4). Closing the inspector marks its auto-open as done,
        // so the session's changes do not open it again.
        main("mac-workspace-narrow-800", CGSize(width: 800, height: 760)) {
            $0.window.setInspector(false)
            $0.window.setSidebar(true)
        }
        main("mac-workspace-narrow-800-nosidebar", CGSize(width: 800, height: 760)) {
            $0.window.setSidebar(false)
            $0.window.setInspector(true)
        }
        main("mac-workspace-wide-1600", CGSize(width: 1600, height: 960)) {
            $0.window.setSidebar(true)
            $0.window.setInspector(true)
        }
        // 13. A turn that searched the web: its step and its first search opened, so the
        // results show as links, and the answer's Sources under it.
        for name in ["mac-search-step", "mac-light-search-step"] {
            let theme = name.hasPrefix("mac-light-") ? "low-light" : "low-dark"
            out.append(
                Shot(name: name, size: window, band: band(theme)) {
                    let app = try await screen("search", theme: theme)
                    app.window.setSidebar(true)
                    app.window.setInspector(false)
                    try openSearch(app)
                    app.windowResized(to: Double(window.width))
                    return (AnyView(RootView(model: app)), true)
                })
        }
        // 13b. A web search running: the same turn while its second search runs, its step
        // open, the first search done and the second live ("Searching the web · …").
        for name in ["mac-live-search", "mac-light-live-search"] {
            let theme = name.hasPrefix("mac-light-") ? "low-light" : "low-dark"
            out.append(
                Shot(name: name, size: window, band: band(theme)) {
                    let app = try await screen("live-search", theme: theme)
                    app.window.setSidebar(true)
                    app.window.setInspector(false)
                    try openStep(app)
                    app.windowResized(to: Double(window.width))
                    return (AnyView(RootView(model: app)), true)
                })
        }
        // 14. Attached files (plan-attachments 10): the attach screen's replay, a message
        // with two images and a PDF. `composer`: a tray of three files ready, the total and
        // the meter's share; `choice`: the tray `attach.stage` and `attach.plan` gave, a
        // PDF waiting for a choice; `drop`: two files dragged over the chat; `transcript`:
        // the message's files above its bubble.
        for name in [
            "mac-attach-composer", "mac-attach-choice", "mac-attach-drop",
            "mac-attach-transcript", "mac-light-attach-composer", "mac-light-attach-choice",
            "mac-light-attach-drop", "mac-light-attach-transcript",
        ] {
            let theme = name.hasPrefix("mac-light-") ? "low-light" : "low-dark"
            let state = String(name.split(separator: "-").last ?? "")
            out.append(
                Shot(name: name, size: window, band: band(theme)) {
                    let app = try await attach(state, theme: theme)
                    app.windowResized(to: Double(window.width))
                    return (AnyView(RootView(model: app)), true)
                })
        }
        // 15. The command menu (ui-spec 5.17): `/` typed, the list open; `/xyz`, a command
        // no one has, in `warning` with the status line's hint; and after Enter on it.
        for (name, text, enter) in [
            ("mac-menu-slash", "/", false), ("mac-menu-filter", "/co", false),
            ("mac-menu-unknown", "/xyz", false), ("mac-menu-unknown-enter", "/xyz", true),
            ("mac-menu-known", "/compact now", false),
        ] {
            out.append(
                Shot(name: name, size: window, band: band("low-dark")) {
                    let app = try await screen("workspace", theme: "low-dark")
                    app.window.setSidebar(true)
                    app.window.setInspector(false)
                    let id = try require(app.selection, "a session on screen")
                    let composer = try require(app.sessions.model(for: id), "its model").composer
                    composer.edited(text, caret: text.utf16.count)
                    if enter {
                        _ = composer.key(.enter([]))
                        await composer.settle()
                    }
                    app.windowResized(to: Double(window.width))
                    return (AnyView(RootView(model: app)), true)
                })
        }
        // 17. Sub-agents (plan-parallel-agents 4.2 to 4.7; the mockup's sections 1 to 5):
        // the agents screen's batch of four in turn 6, one waiting for approval. The
        // window with the chip, the batch's step, the status line and the card; the
        // Agents tab with the second sub-agent selected and open; and the tab alone.
        for name in ["mac-agents-1280", "mac-light-agents-1280"] {
            let theme = name.hasPrefix("mac-light-") ? "low-light" : "low-dark"
            out.append(
                Shot(name: name, size: window, band: band(theme)) {
                    let app = try await agents(theme: theme)
                    app.windowResized(to: Double(window.width))
                    return (AnyView(RootView(model: app)), true)
                })
        }
        for name in ["mac-agents-tab", "mac-light-agents-tab"] {
            let theme = name.hasPrefix("mac-light-") ? "low-light" : "low-dark"
            out.append(
                Shot(name: name, size: CGSize(width: 360, height: 860)) {
                    let app = try await agents(theme: theme)
                    let id = try require(app.selection, "a session on screen")
                    let session = try require(app.sessions.model(for: id), "its model")
                    let view = InspectorView(
                        model: session.inspector, approvals: session.approvals,
                        agents: session.agents
                    )
                    .lowRoot(app.look).environment(\.keymap, app.keymap)
                    .preferredColorScheme(app.look.palette.dark ? .dark : .light)
                    return (AnyView(view), false)
                })
        }
        // 16. "Add a model from Hugging Face" (ui-spec 6.5), as its sheet shows it.
        for (name, text, state) in hfShots {
            out.append(
                Shot(name: name, size: CGSize(width: 680, height: 560)) {
                    try await hfDialog(text, state: state)
                })
        }
        return out
    }

    static let hfLink =
        "https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF/blob/main/Qwen3VL-4B-Instruct-Q4_K_M.gguf"

    /// "Add a model from Hugging Face": empty; the long link as pasted; looked up, its
    /// files listed; the lookup under way; failed; and words that are not an address.
    static let hfShots: [(String, String, String)] = [
        ("mac-hf-empty", "", "typed"), ("mac-hf-long", hfLink, "typed"),
        ("mac-hf-files", hfLink, "files"), ("mac-hf-looking", hfLink, "looking"),
        ("mac-hf-failed", "Qwen/Qwen3-VL-4B-Instruct", "failed"),
        ("mac-hf-invalid", "qwen 4b", "typed"),
    ]

    /// The dialog on the models screen with `text` in its field: as typed, looked up, being
    /// looked up, or failed.
    static func hfDialog(_ text: String, state: String) async throws -> (AnyView, Bool) {
        let app = try await screen("models", theme: "low-dark")
        let host = try require(app.client as? FakeHost, "the fake host")
        host.on(RPC.ModelsFiles.self) { _ in
            RepoFiles(
                repo: "Qwen/Qwen3-VL-4B-Instruct-GGUF",
                files: [
                    RepoFile(
                        label: "Qwen3VL-4B-Instruct-Q4_K_M.gguf", size: 2_497_000_000, fit: .fits,
                        ctx: 65536),
                    RepoFile(
                        label: "Qwen3VL-4B-Instruct-Q8_0.gguf", size: 4_280_000_000, fit: .fits,
                        ctx: 32768, kv: "q8_0"),
                    RepoFile(
                        label: "Qwen3VL-4B-Instruct-F16.gguf", size: 8_050_000_000, fit: .tight,
                        ctx: 8192),
                ], recommended: 0, targetCtx: 65536)
        }
        let spec = HfAddress.parse(text)?.spec ?? ""
        switch state {
        case "looking": app.models.lookup = .reading(spec: spec)
        case "failed":
            app.models.lookup = .failed(
                spec: spec, message: "no model repo `\(spec)` with revision `main`")
        default: app.models.lookup = .idle
        }
        let view = HfDialog(
            model: app.models, address: .constant(text), lookUpOnOpen: state == "files",
            onChooseFile: {}, close: {}
        )
        .padding(Tokens.Space.sp20)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(app.look.color(.background))
        .lowRoot(app.look).environment(\.keymap, app.keymap)
        .preferredColorScheme(.dark)
        return (AnyView(view), false)
    }

    /// Open the step of the session's first web search, and that search's row.
    static func openSearch(_ app: AppModel) throws {
        let id = try require(app.selection, "a session on screen")
        let transcript = try require(app.sessions.model(for: id)?.transcript, "its transcript")
        let search = try require(
            transcript.cells.first { $0.search != nil }, "a web search in the transcript")
        for case .step(let step) in transcript.rows where step.cells.contains(search.index) {
            if !transcript.isOpen(step: step) { transcript.toggle(step: step) }
        }
        transcript.setOpen(search, true)
    }

    /// Open the step of the transcript's web searches, its searches closed.
    static func openStep(_ app: AppModel) throws {
        let id = try require(app.selection, "a session on screen")
        let transcript = try require(app.sessions.model(for: id)?.transcript, "its transcript")
        let search = try require(
            transcript.cells.first { $0.search != nil }, "a web search in the transcript")
        for case .step(let step) in transcript.rows where step.cells.contains(search.index) {
            if !transcript.isOpen(step: step) { transcript.toggle(step: step) }
        }
    }

    /// A built-in theme's `background`, the header band's fill.
    static func band(_ theme: String) -> NSColor {
        let c = (Palette.builtin[theme] ?? .lowDark).base.background
        return NSColor(
            srgbRed: CGFloat(c.r) / 255, green: CGFloat(c.g) / 255, blue: CGFloat(c.b) / 255,
            alpha: 1)
    }

    // MARK: Screens

    /// The app after a screen's replay, on the theme given, its session selected.
    static func screen(_ name: String, theme: String) async throws -> AppModel {
        try await screen(
            Fixture(contentsOf: ui.appendingPathComponent("screens/\(name).jsonl")), theme: theme)
    }

    /// The moment every screen is taken at: `now` in the screens fixtures.
    static let now = Date(timeIntervalSince1970: 1_795_773_600)

    /// The app after a fixture's replay, as `screen(_:theme:)`; `clock` in place of `now`.
    static func screen(
        _ fixture: Fixture, theme: String, clock: (any WallClock)? = nil
    ) async throws -> AppModel {
        let host = FakeHost()
        FixturePlayer.install(fixture, on: host)
        var env = AppEnvironment.testing(now: now)
        env.defaults = MemoryDefaults()
        if let clock { env.clock = clock }
        let app = AppModel(client: host, env: env)
        await app.start()
        await host.settle()
        set(theme, on: app)
        let attached = fixture.lines.first { $0.method == "session.attach" }?
            .message["params"]?["id"]?.stringValue
        if let attached {
            await app.select(SessionID(attached))
            await host.settle()
        }
        return app
    }

    /// The attach screen in one of its states (`composer`, `choice`, `drop`, `transcript`),
    /// the sidebar open and the inspector closed.
    static func attach(_ state: String, theme: String) async throws -> AppModel {
        let app = try await screen("attach", theme: theme)
        app.window.setSidebar(true)
        app.window.setInspector(false)
        let id = try require(app.selection, "a session on screen")
        let session = try require(app.sessions.model(for: id), "its model")
        let composer = session.composer
        let host = try require(app.client as? FakeHost, "the fake host")
        switch state {
        case "composer":
            // Three files of the case's own, so their pictures are real.
            let files = try SelfTest.attachFiles(named: [
                "screenshot.png", "report.pdf", "notes.md",
            ])
            let staged = [
                StagedFile(
                    blob: String(repeating: "a1", count: 32), name: "screenshot.png",
                    mediaType: "image/png", kind: .image, bytes: 421_888,
                    facts: FileFacts(width: 1456, height: 819), thumb: files[0].path),
                StagedFile(
                    blob: String(repeating: "c3", count: 32), name: "report.pdf",
                    mediaType: "application/pdf", kind: .pdf, bytes: 1_843_200,
                    facts: FileFacts(pages: 12, textLayer: true)),
                StagedFile(
                    blob: String(repeating: "f6", count: 32), name: "notes.md",
                    mediaType: "text/markdown", kind: .text, bytes: 9_120,
                    facts: FileFacts(lines: 212)),
            ]
            let plans = [
                (1_600, "1456 × 819 · 412 KB · ≈ 1.6K tok"), (41_000, "PDF · 12 pages · ≈ 41K tok"),
                (2_400, "Markdown · 212 lines · ≈ 2.4K tok"),
            ]
            var byBlob: [String: FilePlan] = [:]
            for (file, plan) in zip(staged, plans) {
                byBlob[file.blob] = FilePlan(
                    sent: .native, tokens: plan.0, bytes: file.bytes, facts: plan.1)
            }
            host.replyAttach(files: staged, plans: byBlob)
            let known = byBlob
            host.on(RPC.AttachPlan.self) { params in
                AttachPlanned(
                    plans: params.files.compactMap { known[$0.blob] },
                    total: FileTotal(
                        files: 3, tokens: 45_000, bytes: 2_274_208,
                        line: "3 files · ≈ 45K tokens · about $0.18 to read once", fits: true))
            }
            composer.attach(files)
            composer.edited("What changed between these two?", caret: 31)
        case "choice", "drop":
            host.replyStage(
                from: try Fixture(contentsOf: ui.appendingPathComponent("screens/attach.jsonl")))
            composer.addFiles([
                FileSource(
                    path: "/Users/demo/Library/Caches/low/paste/paste-20261127-0931.png",
                    name: "Pasted image", temp: true),
                FileSource(path: "/Users/demo/Documents/manual.pdf"),
            ])
            composer.edited("Compare the two and list what changed.", caret: 38)
        default:
            // The message's images with pictures of the case's own, and the Context tab.
            let shots = try SelfTest.attachFiles(
                named: ["screenshot.png", "report.pdf", "diagram.png"], folder: "screens")
            if let cell = session.transcript.cells.first(where: { $0.files != nil })?.cell {
                var put = cell
                put.version += 1
                put.files = cell.files?.map { card in
                    var card = card
                    if card.name == "screenshot.png" { card.thumb = shots[0].path }
                    if card.name == "diagram.png" { card.thumb = shots[2].path }
                    return card
                }
                host.emit(.session(SessionUpdate(id: id, seq: session.seq + 1, cells: [.put(put)])))
                await host.settle()
            }
            app.window.setInspector(true)
            app.window.setTab(.context, for: id)
            session.inspector.show(.context)
            session.inspector.appeared()
            await session.inspector.settle()
        }
        await composer.settle()
        if state == "drop" {
            composer.dragging(["/Users/demo/Desktop/chart.png", "/Users/demo/Desktop/q3.pdf"])
        }
        // Thumbnails are made off the main actor.
        try await Task.sleep(for: .milliseconds(300))
        return app
    }

    /// The workspace screen with the inspector open on Review and the first diff loaded.
    static func workspace(theme: String) async throws -> AppModel {
        let app = try await screen("workspace", theme: theme)
        app.window.setSidebar(true)
        app.window.setInspector(true)
        let inspector = try inspector(of: app)
        inspector.show(.changes)
        inspector.appeared()
        for _ in 0..<200 {
            if case .loaded = inspector.diff { break }
            try await Task.sleep(for: .milliseconds(5))
        }
        return app
    }

    /// The agents screen as `Screen::Agents` sets it up: the inspector on Agents, the
    /// second sub-agent of turn 6 selected and open, its steps read.
    static func agents(theme: String) async throws -> AppModel {
        let app = try await screen("agents", theme: theme)
        let id = try require(app.selection, "a session on screen")
        let agents = try require(app.sessions.model(for: id), "its model").agents
        app.window.setSidebar(true)
        app.openInspector(on: .agents, for: id)
        let key = AgentTreeRows.agentKey("toolu_02")
        agents.select(key)
        agents.setOpen(key, true)
        await agents.settle()
        return app
    }

    /// The Usage page on the week by model, with the model manager's sidebar.
    static func usage() async throws -> AppModel {
        let app = try await screen("models", theme: "low-dark")
        let host = try require(app.client as? FakeHost, "the fake host")
        let url = ui.appendingPathComponent("usage-summary.json")
        let all = try JSONDecoder().decode([String: JSONValue].self, from: Data(contentsOf: url))
        host.replyUsage(try require(all["by_model"], "by_model").decode(UsageSummary.self))
        app.openUsage("week")
        await app.usage.settled()
        await host.settle()
        app.windowResized(to: 1280)
        return app
    }

    /// The selected session's inspector.
    static func inspector(of app: AppModel) throws -> InspectorModel {
        let id = try require(app.selection, "a session on screen")
        return try require(app.sessions.model(for: id)?.inspector, "its inspector")
    }

    /// The Review tab as the captures show it: the first hunk kept, a comment saved on the
    /// long line and another being written.
    static func review(_ app: AppModel, _ given: InspectorModel? = nil) async throws {
        let inspector = try given ?? inspector(of: app)
        app.window.setInspector(true)
        inspector.show(.changes)
        if let lexer = inspector.files["src/lexer.rs"] {
            if let first = lexer.hunks.first { inspector.toggleKeep("src/lexer.rs", first) }
            inspector.beginComment(
                "src/lexer.rs", line: 62,
                code: "        // scan() skips trivia once, so a comment that ends a chunk")
            inspector.setCommentText(
                "Can skip_trivia stay out of next() entirely? scan() already calls it.")
            inspector.saveComment()
            inspector.beginComment(
                "src/lexer.rs", line: 63, code: "        let tok = self.scan()?;")
            inspector.setCommentText("Keep the ? here")
        }
        await inspector.settle()
    }

    static func set(_ theme: String, on app: AppModel) {
        guard theme != app.env.info.theme.name else { return }
        app.env.info.theme = Theme(
            name: theme, dark: theme != "low-light", colors: Theme.lowDark.colors)
    }

    struct Missing: Error, CustomStringConvertible {
        var description: String
    }

    static func require<T>(_ value: T?, _ what: String) throws -> T {
        guard let value else { throw Missing(description: "no \(what)") }
        return value
    }

    // MARK: Drawing

    /// Put a shot's window up, let it settle, draw it and write its files; their names.
    static func capture(_ shot: Shot, into dir: URL) async throws -> [String] {
        let (view, chrome) = try await shot.make()
        let window = makeWindow(view, size: shot.size, chrome: chrome)
        defer { window.close() }
        for _ in 0..<40 {
            window.contentView?.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(25))
        }
        if chrome, let band = shot.band { paintBand(band, in: window) }
        let frame =
            chrome ? (window.contentView?.superview ?? window.contentView) : window.contentView
        guard let frame, let rep = frame.bitmapImageRepForCachingDisplay(in: frame.bounds) else {
            throw Missing(description: "nothing drawn")
        }
        frame.cacheDisplay(in: frame.bounds, to: rep)
        var names: [String] = []
        let fullName = shot.name + ".png"
        try png(rep).write(to: dir.appendingPathComponent("full").appendingPathComponent(fullName))
        names.append("full/" + fullName)
        if let tile = shot.tile {
            let scale = CGFloat(rep.pixelsHigh) / shot.size.height
            let step = Int((tile * scale).rounded())
            var top = 0
            var n = 1
            while top < rep.pixelsHigh {
                let h = min(step, rep.pixelsHigh - top)
                guard let part = crop(rep, y: top, height: h) else { break }
                let name = "\(shot.name)-\(n).png"
                try png(scaled(part)).write(to: dir.appendingPathComponent(name))
                names.append(name)
                top += step
                n += 1
            }
        } else {
            try png(scaled(rep)).write(to: dir.appendingPathComponent(fullName))
            names.append(fullName)
        }
        return names
    }

    /// The header band as the app's scene draws it (4.1, `HeaderBand`): `.toolbarBackground`
    /// does not reach a window that is not a SwiftUI scene, so the solid `background` fill
    /// is laid under the toolbar's items here, from the sidebar's edge to the window's right
    /// edge (the sidebar keeps its own fill up to the top).
    static func paintBand(_ color: NSColor, in window: NSWindow) {
        guard let titlebar = window.standardWindowButton(.closeButton)?.superview,
            let root = window.contentView
        else { return }
        var left: CGFloat = 0
        if let outer = splitViews(in: root).first, outer.arrangedSubviews.count > 1,
            let sidebar = outer.arrangedSubviews.first, !sidebar.isHidden,
            sidebar.frame.width >= 1, !outer.isSubviewCollapsed(sidebar)
        {
            left = sidebar.convert(sidebar.bounds, to: nil).maxX + outer.dividerThickness
        }
        let band = Band(
            frame: NSRect(
                x: left, y: 0, width: max(0, titlebar.bounds.width - left),
                height: titlebar.bounds.height))
        band.color = color
        let toolbar = titlebar.subviews.first {
            String(describing: type(of: $0)).contains("Toolbar")
        }
        titlebar.addSubview(band, positioned: .below, relativeTo: toolbar)
    }

    /// A solid fill drawn in `draw(_:)`, which `cacheDisplay` renders (a layer's colour it
    /// does not).
    final class Band: NSView {
        var color: NSColor = .clear

        override func draw(_ dirtyRect: NSRect) {
            color.setFill()
            bounds.fill()
        }
    }

    /// The vertical split views under `view`, outermost first.
    static func splitViews(in view: NSView) -> [NSSplitView] {
        var out: [NSSplitView] = []
        if let split = view as? NSSplitView, split.isVertical { out.append(split) }
        for sub in view.subviews { out += splitViews(in: sub) }
        return out
    }

    /// A window as tall as its shot asks: a titled window is otherwise kept within the
    /// screen's height, so a 1300 pt shot came out as tall as the screen. It never becomes
    /// the key or main window, so a capture takes no focus (it was never key before: the
    /// app does not activate, so it draws the same).
    final class ScreenWindow: NSWindow {
        override func constrainFrameRect(_ frameRect: NSRect, to screen: NSScreen?) -> NSRect {
            frameRect
        }

        override var canBecomeKey: Bool { false }
        override var canBecomeMain: Bool { false }
    }

    static func makeWindow(_ view: AnyView, size: CGSize, chrome: Bool) -> NSWindow {
        let style: NSWindow.StyleMask =
            chrome
            ? [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView]
            : [.borderless]
        let window = ScreenWindow(
            contentRect: NSRect(origin: .zero, size: size), styleMask: style, backing: .buffered,
            defer: false)
        window.isReleasedWhenClosed = false
        let host = NSHostingView(rootView: view)
        if chrome {
            // As the app's scene sets it: the unified toolbar without the title.
            host.sceneBridgingOptions = [.toolbars]
            window.toolbar = NSToolbar(identifier: "screens")
            window.toolbarStyle = .unified
            window.titleVisibility = .hidden
        }
        window.contentView = host
        window.setContentSize(size)
        // Far off screen: drawn, never seen. Ordered in without activating anything (the
        // app's policy is `.prohibited`), so the toolbar is laid out as in the app.
        window.setFrameOrigin(NSPoint(x: -30_000, y: -30_000))
        window.orderFront(nil)
        return window
    }

    static func png(_ rep: NSBitmapImageRep) throws -> Data {
        guard let data = rep.representation(using: .png, properties: [:]) else {
            throw Missing(description: "no PNG")
        }
        return data
    }

    /// Rows `y..<y + height` of an image, from its top.
    static func crop(_ rep: NSBitmapImageRep, y: Int, height: Int) -> NSBitmapImageRep? {
        guard let image = rep.cgImage,
            let part = image.cropping(to: CGRect(x: 0, y: y, width: rep.pixelsWide, height: height))
        else { return nil }
        return NSBitmapImageRep(cgImage: part)
    }

    /// The image with its long side at `scaledSide` pixels (never larger than it was).
    static func scaled(_ rep: NSBitmapImageRep) -> NSBitmapImageRep {
        let (w, h) = (CGFloat(rep.pixelsWide), CGFloat(rep.pixelsHigh))
        let k = min(1, scaledSide / max(w, h))
        let (sw, sh) = (Int((w * k).rounded()), Int((h * k).rounded()))
        guard k < 1, let image = rep.cgImage,
            let ctx = CGContext(
                data: nil, width: sw, height: sh, bitsPerComponent: 8, bytesPerRow: 0,
                space: CGColorSpace(name: CGColorSpace.sRGB)!,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return rep }
        ctx.interpolationQuality = .high
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: sw, height: sh))
        return ctx.makeImage().map(NSBitmapImageRep.init(cgImage:)) ?? rep
    }
}
