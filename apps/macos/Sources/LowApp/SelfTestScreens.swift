import AppKit
import Foundation
import LowClient
import LowModels
import LowProtocol
import LowUI

// The cases of ui-spec 10.5 that `--case` asks for (`low_view::selftest::Case`): each puts
// one screen up, lets it settle, then holds it still for two seconds and counts the host
// updates the app applied that nothing the user did caused. Each case's line in the report
// is `low_view::selftest::CaseReport`: `case`, `idle_2s`, `input_2s`, `idle_causes` and
// `problem`.

/// One case's numbers (`low_view::selftest::CaseReport`).
struct SelfTestCase {
    var name: String
    /// Host update batches applied in the window; 0 to pass.
    var idle = 0
    /// Input events the app received meanwhile (the pointer over the window), not counted.
    var input = 0
    /// The kinds of the counted updates, `xN` when one came N times.
    var causes: [String] = []
    /// Why the case could not be measured.
    var problem: String?
    /// The review case: the inspector's split item's narrowest and widest, its width at the
    /// end, and how far moving its divider by `reviewMove` changed it.
    var inspector: (min: Double, max: Double, width: Double, moved: Double)?
    /// The review case: from opening Review on the 30-file change set to its first frame,
    /// in milliseconds (`review_open_ms`, at most `reviewOpenMaxMs`; MAC-INSPECTOR, L-05).
    var reviewOpenMs: Double?

    /// The most `review_open_ms` may be (`low_view::selftest::REVIEW_OPEN_MAX_MS`).
    static let reviewOpenMaxMs = 150.0

    /// Its time is held to its limit in a release build only (`SelfTest.debugBuild`).
    var ok: Bool {
        problem == nil && idle == 0 && inspectorOK
            && (SelfTest.debugBuild || (reviewOpenMs ?? 0) <= SelfTestCase.reviewOpenMaxMs)
    }

    /// The review case's widths are 4.4's and the move took the whole 200 pt.
    var inspectorOK: Bool {
        guard name == "review" else { return true }
        guard let i = inspector else { return false }
        return abs(i.min - Double(Tokens.Layout.inspectorMin)) < 0.5
            && abs(i.max - Double(Tokens.Layout.inspectorMax)) < 0.5
            && abs(i.moved - SelfTest.reviewMove) <= 1
    }

    /// Its object in the report, in the field order of `CaseReport`.
    func json(quoted: (String) -> String) -> String {
        var fields = [
            ("case", quoted(name)), ("idle_2s", "\(idle)"), ("input_2s", "\(input)"),
        ]
        if !causes.isEmpty {
            fields.append(("idle_causes", "[" + causes.map(quoted).joined(separator: ",") + "]"))
        }
        if let problem { fields.append(("problem", quoted(problem))) }
        if let i = inspector {
            func n(_ v: Double) -> String { String(format: "%.1f", v) }
            fields += [
                ("inspector_min", n(i.min)), ("inspector_max", n(i.max)),
                ("inspector_w", n(i.width)), ("inspector_moved", n(i.moved)),
            ]
        }
        if let reviewOpenMs {
            fields.append(("review_open_ms", String(format: "%.0f", reviewOpenMs)))
        }
        return "{" + fields.map { "\(quoted($0.0)):\($0.1)" }.joined(separator: ",") + "}"
    }
}

extension SelfTest {
    /// How long a screen settles before it is held still.
    static let settle: Duration = .milliseconds(600)

    /// The cases `--case` asked for, in their order, on the session the test opened.
    func runCases(_ session: SessionModel) async -> [SelfTestCase] {
        var out: [SelfTestCase] = []
        for name in options.selfTestCases {
            var result: SelfTestCase
            switch name {
            case "workspace": result = await workspaceCase(session)
            case "terminal": result = await terminalCase(session)
            case "models": result = await modelsCase()
            case "settings": result = await settingsCase()
            case "background": result = await backgroundCase(session)
            case "usage": result = await usageCase()
            case "settle": result = await settleCase(session)
            case "review": result = await reviewCase(session)
            case "launch": result = await launchCase(session)
            case "attach": result = await attachCase(session)
            case "attach_drop": result = await attachDropCase(session)
            case "agents": result = await agentsCase(session)
            case "agent_sheet": result = await agentSheetCase(session)
            case "switch": result = await switchCase(session)
            case "history": result = await historyCase(session)
            default: result = SelfTestCase(name: name, problem: "no such case")
            }
            result.name = name
            out.append(result)
        }
        return out
    }

    /// Two idle seconds: the host update batches applied, except those whose every event
    /// `ignored` says is expected, and the input received.
    func hold(ignoring ignored: @escaping (HostEvent) -> Bool = { _ in false }) async
        -> SelfTestCase
    {
        var result = SelfTestCase(name: "")
        var causes: [(String, Int)] = []
        model.eventTap = { events in
            let counted = events.filter { !ignored($0) }
            guard !counted.isEmpty else { return }
            result.idle += 1
            for kind in counted.map(Self.kind) {
                if let i = causes.firstIndex(where: { $0.0 == kind }) {
                    causes[i].1 += 1
                } else {
                    causes.append((kind, 1))
                }
            }
        }
        var input = 0
        let monitor = NSEvent.addLocalMonitorForEvents(matching: .any) { event in
            MainActor.assumeIsolated { input += 1 }
            return event
        }
        try? await Task.sleep(for: .seconds(2))
        if let monitor { NSEvent.removeMonitor(monitor) }
        model.eventTap = nil
        result.input = input
        result.causes = causes.map { $0.1 > 1 ? "\($0.0) x\($0.1)" : $0.0 }
        return result
    }

    /// The workspace after things moved: the inspector opens and closes, the jump pill
    /// comes in and goes with a jump (its glide), then after `settle_ms` nothing may change
    /// (3.8). SwiftUI ends its own transitions; the case shows that nothing the app drives
    /// keeps going. (Hovering a row is not driven: the case sends no pointer events.)
    func settleCase(_ session: SessionModel) async -> SelfTestCase {
        model.route = .workspace
        model.setView(.rich, for: session.id)
        model.toggleInspector()
        try? await Task.sleep(for: .milliseconds(Tokens.Motion.slowMs))
        model.toggleInspector()
        try? await Task.sleep(for: .milliseconds(Tokens.Motion.slowMs))
        // Far from the end: the pill rises in; the jump glides back and it leaves.
        session.transcript.userScrolled(.up, distanceFromEnd: 2 * FollowState.pillDistance)
        try? await Task.sleep(for: .milliseconds(Tokens.Motion.baseMs))
        session.transcript.jumpToLatest()
        try? await Task.sleep(for: .milliseconds(Tokens.Motion.settleMs))
        try? await Task.sleep(for: Self.settle)
        return await hold()
    }

    /// The workspace as the launch animation leaves it: play it over the workspace, wait
    /// for its end, then check it took at most `intro_max_ms` and left nothing behind, and
    /// hold the window still.
    func launchCase(_ session: SessionModel) async -> SelfTestCase {
        model.route = .workspace
        model.setView(.rich, for: session.id)
        try? await Task.sleep(for: Self.settle)
        launch.start()
        let limit = Date().addingTimeInterval(2 * Double(Tokens.Motion.introMaxMs) / 1000)
        while launch.playing && Date() < limit {
            try? await Task.sleep(for: .milliseconds(20))
        }
        guard !launch.playing else {
            launch.skip()
            return SelfTestCase(name: "launch", problem: "the launch animation did not end")
        }
        launchMs = launch.lastMs ?? 0
        // The overlay leaves the view tree on the next update.
        try? await Task.sleep(for: .milliseconds(Tokens.Motion.settleMs))
        launchLive = launch.live
        if launchLive > 0 {
            return SelfTestCase(name: "launch", problem: "the launch left \(launchLive) live")
        }
        if launchMs <= 0 || launchMs > Double(Tokens.Motion.introMaxMs) {
            return SelfTestCase(name: "launch", problem: "the launch took \(Int(launchMs)) ms")
        }
        try? await Task.sleep(for: Self.settle)
        return await hold()
    }

    /// The workspace with the session on screen and its composer focused.
    func workspaceCase(_ session: SessionModel) async -> SelfTestCase {
        model.route = .workspace
        model.setView(.rich, for: session.id)
        model.window.requestFocus(.composer)
        session.composer.requestFocus()
        try? await Task.sleep(for: Self.settle)
        guard Self.composerFocused() else {
            return SelfTestCase(name: "workspace", problem: "the composer did not take focus")
        }
        return await hold()
    }

    /// Whether the key window's first responder is a text view that is not a field's
    /// editor: the composer.
    static func composerFocused() -> Bool {
        let window = NSApp.keyWindow ?? NSApp.mainWindow ?? NSApp.windows.first { $0.isVisible }
        guard let view = window?.firstResponder as? NSTextView else { return false }
        return !view.isFieldEditor
    }

    /// The session in the terminal view.
    func terminalCase(_ session: SessionModel) async -> SelfTestCase {
        model.route = .workspace
        model.setView(.terminal, for: session.id)
        try? await Task.sleep(for: Self.settle)
        await session.terminal.idle()
        let result = await hold()
        model.setView(.rich, for: session.id)
        return result
    }

    /// The model manager's Downloads with a download paused at 40 percent.
    func modelsCase() async -> SelfTestCase {
        model.openModels(on: .activity)
        try? await Task.sleep(for: Self.settle)
        // A paused download needs no network: the job the host would send for one.
        let now = Int(Date().timeIntervalSince1970)
        let total = 2_000_000_000
        model.apply([
            .job(
                Job(
                    id: JobID(900_001), spec: .pull(spec: "granite-4.2-3b"),
                    title: "granite-4.2-3b", state: .cancelled, done: total * 2 / 5,
                    total: total, started: now, updated: now))
        ])
        try? await Task.sleep(for: Self.settle)
        guard model.route == .models, model.models.tab == .activity else {
            return SelfTestCase(name: "models", problem: "the model manager did not open")
        }
        guard model.models.downloads.contains(where: { $0.state == .paused }) else {
            return SelfTestCase(name: "models", problem: "no download is shown paused")
        }
        let result = await hold()
        model.back()
        return result
    }

    /// The Usage page on the last 7 days (6.13): once its summary came, nothing asks or
    /// redraws while it is held still (no timers, no polling).
    func usageCase() async -> SelfTestCase {
        if let fake = model.client as? FakeHost {
            // The demo's fixtures have no usage history: an empty week.
            fake.reply(
                RPC.UsageSummary.self,
                with: UsageSummary(
                    from: model.usage.today, to: model.usage.today,
                    prices: PricesInfo(version: "demo")))
        }
        model.openUsage("week")
        await model.usage.settled()
        // A first run reads older sessions in: its job ends and the page asks once more.
        try? await Task.sleep(for: Self.settle)
        await model.usage.settled()
        guard model.route == .usage else {
            return SelfTestCase(name: "usage", problem: "the Usage page did not open")
        }
        if case .failed(let why) = model.usage.phase {
            return SelfTestCase(name: "usage", problem: "usage.summary failed: \(why)")
        }
        let result = await hold()
        model.back()
        return result
    }

    /// The Settings window.
    func settingsCase() async -> SelfTestCase {
        let before = Set(NSApp.windows.map(ObjectIdentifier.init))
        guard Self.openSettings() else {
            return SelfTestCase(name: "settings", problem: "the menu bar has no Settings item")
        }
        var settings: NSWindow?
        let end = Date().addingTimeInterval(3)
        while settings == nil && Date() < end {
            try? await Task.sleep(for: .milliseconds(50))
            settings = NSApp.windows.first {
                $0.isVisible && !before.contains(ObjectIdentifier($0))
                    && $0.identifier?.rawValue.localizedCaseInsensitiveContains("settings")
                        == true
            }
        }
        guard let settings else {
            return SelfTestCase(name: "settings", problem: "the Settings window did not open")
        }
        try? await Task.sleep(for: Self.settle)
        let result = await hold()
        settings.close()
        try? await Task.sleep(for: .milliseconds(200))
        return result
    }

    /// "Settings…" in the app menu (⌘,), as the user would choose it: SwiftUI opens its
    /// Settings scene only through its own item.
    static func openSettings() -> Bool {
        for top in NSApp.mainMenu?.items ?? [] {
            guard let menu = top.submenu else { continue }
            if let i = menu.items.firstIndex(where: {
                $0.keyEquivalent == "," && $0.keyEquivalentModifierMask == .command
            }) {
                menu.performActionForItem(at: i)
                return true
            }
        }
        return false
    }

    /// The workspace on `session` while another session of its project runs a scripted
    /// turn in the background: that session's own state changes (its sidebar row) are not
    /// counted, everything else is.
    func backgroundCase(_ session: SessionModel) async -> SelfTestCase {
        model.route = .workspace
        model.setView(.rich, for: session.id)
        guard let project = model.sidebar.project(of: session.id) else {
            return SelfTestCase(name: "background", problem: "the session has no project")
        }
        let other: SessionID
        do {
            other = try await startBackgroundTurn(in: project, besides: session.id)
        } catch {
            return SelfTestCase(name: "background", problem: "the background turn: \(error)")
        }
        var seen = 0
        let result = await hold { event in
            let own = Self.concerns(event, session: other, project: project)
            if own { seen += 1 }
            return own
        }
        guard seen > 0 else {
            var failed = result
            failed.problem = "the background session's turn sent nothing in the window"
            return failed
        }
        return result
    }

    /// Whether `event` is the background session's own: its status, title, opening and
    /// closing, and its project's listing changing because of it.
    static func concerns(_ event: HostEvent, session: SessionID, project: ProjectID) -> Bool {
        switch event {
        case .app(.status(let id, _, _, _)), .app(.titled(let id, _)), .app(.sessionClosed(let id)):
            id == session
        case .app(.sessionOpened(let id, _, _)): id == session
        case .app(.sessionsChanged(let p)): p == project
        default: false
        }
    }

    /// Open a second session in `project`, without showing it, and start a turn in it that
    /// runs for a few seconds. The demo's host is told to act it out.
    private func startBackgroundTurn(in project: ProjectID, besides shown: SessionID)
        async throws -> SessionID
    {
        guard let fake = model.client as? FakeHost else {
            let opened = try await model.client.openSession(.new(project: project))
            try? await Task.sleep(for: .milliseconds(300))
            _ = try await model.client.send(opened.id, text: "Tell me a long story.")
            return opened.id
        }
        // FakeHost: another session of the fixture's (or one of its own), working for 1.5 s.
        let other =
            model.sidebar.allSessions.first { $0.id != shown }?.id
            ?? SessionID("self-test-background")
        fake.run {
            fake.emit(.app(.status(id: other, status: .running)))
            for step in 1...5 {
                try? await Task.sleep(for: .milliseconds(300))
                fake.emit(.app(.status(id: other, status: .running, detail: "step \(step)")))
            }
            fake.emit(.app(.status(id: other, status: .finished)))
        }
        return other
    }
}
