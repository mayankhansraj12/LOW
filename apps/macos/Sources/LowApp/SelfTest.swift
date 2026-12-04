import AppKit
import Darwin
import Foundation
import LowClient
import LowModels
import LowProtocol
import LowUI

/// `--self-test`: open the window, run one turn, then measure two idle seconds, print one
/// line of JSON and exit: 0 when nothing happened while idle and the answer arrived.
///
/// It runs on either host:
///
/// - `--demo --self-test`: FakeHost replays a fixture (`--fixture`, default chat_basic).
///   No Rust and no files; the host's numbers are `null`.
/// - `--self-test`: the bundled `low host --stdio` with a mock model, in a temporary
///   LOW_HOME that `SelfTest.prepareHost()` made before the host started. The test adds a
///   project, opens a new session in it, sends one message and waits for the scripted
///   answer. It stops before touching anything if the host reports another LOW_HOME.
///
/// Fields:
///
/// - `ui`: `swiftui`; `host`: `fake` or `real`.
/// - `first_frame_ms`: process start to the first main-loop turn after the window's
///   content appeared.
/// - `footprint_mb`, `host_footprint_mb`: physical footprint of the app and of the host
///   (what Activity Monitor shows as Memory).
/// - `idle_updates_2s`: host event batches the app applied while idle. Must be 0.
/// - `idle_wakeups_2s`: times the main thread woke up while idle (the sleep that ends the
///   window counts once).
/// - `idle_input_events_2s`: input the app received meanwhile (the pointer moving over
///   the window wakes it legitimately; the egui self-test reports the same).
/// - `idle_cpu_ms_2s`, `host_idle_cpu_ms_2s`: CPU time each process used while idle.
/// - `cells`: cells in the session at the end. At least 2: the question and the answer.
/// - `term_idle_updates_2s`: host event batches applied in two idle seconds with the
///   session in the terminal view (10.5). Must be 0.
/// - `jump_distance`, `jump_pill`: "Jump to latest" from the top of 400 rows of mixed
///   height (1.4): how far from the end the view landed (at most 1) and whether the pill
///   stayed (it must not).
/// - `launch_ms`, `launch_live`: how long the launch animation ran from its first frame to
///   its end (at most `intro_max_ms`, 2200), and what it left live afterwards: its overlay
///   still in the window, or still playing (`low_view::selftest::Report`). Measured by the
///   `launch` case; 0 and 0 when it did not run.
/// - `switch_ms`, `switch_back_ms`, `switch_cold_ms`, `switch_kept_ms`, `switch_reparsed`,
///   `switch_kept_moved_pt`: what the `switch` case measured (`SelfTestSwitch.swift`); left
///   out when it did not run.
/// - `history_cells` to `history_cuts_main`, `history_frames` to `history_drift_at`: what
///   the `history` case measured (`SelfTestHistory.swift`); left out when it did not run.
/// - `switch_kept_at`: where the `switch` case left the long session and where it came
///   back, in words; `switch_not_shown`: the switches no frame showed in time, and why (a
///   median over them is null).
/// - `low_memory`: the host's low-memory mode (8 GB or less), on the real host.
/// - `debug`: true in a debug build (`debugBuild`), whose times are reported and not held
///   to their limits; the counts still are. Left out otherwise.
@MainActor final class SelfTest {
    let model: AppModel
    let options: LaunchOptions
    /// The launch animation, which the `launch` case plays.
    let launch: LaunchStage
    /// What the `launch` case measured.
    var launchMs: Double = 0
    var launchLive = 0
    /// What the `switch` case measured: the median switch to its biggest session, and the
    /// messages a switch back to a kept session parsed again.
    var switchMs: Double?
    var switchReparsed = 0
    /// A return to a session whose screen is kept (one of the last five, L-04), from the
    /// click to its frame: `switch_back_ms`, at most `switchBackMaxMs` (MAC-SHELL).
    var switchBackMs: Double?
    /// The most `switch_back_ms` may be (`low_view::selftest::SWITCH_BACK_MAX_MS`).
    static let switchBackMaxMs = 150.0
    /// The long session's first switch, which the host had not open, to content at its end
    /// (`switch_cold_ms`); its returns while kept, to the first frame showing it as it was
    /// left (`switch_kept_ms`, the median); and how far the row read at its top moved when it
    /// came back after being left scrolled up (`switch_kept_moved_pt`).
    var switchColdMs: Double?
    var switchKeptMs: Double?
    var switchKeptMovedPt: Double?
    /// Where the long session was left and where it came back, in words
    /// (`switch_kept_at`).
    var switchKeptDetail: String?
    /// The switches no frame showed in time, and why (`switch_not_shown`).
    var switchNotShown: [String] = []
    /// What the `history` case measured.
    var history: HistoryResult?
    /// The window's transcripts report to it, for the `switch` and `history` cases.
    let probe: TranscriptProbe? = TranscriptProbe()
    private var firstFrameMs: Double?
    private var frameWaiters: [CheckedContinuation<Void, Never>] = []
    private var wakeups = 0
    private var inputEvents = 0
    private var observer: CFRunLoopObserver?
    private var eventMonitor: Any?
    private var finished = false

    init(model: AppModel, options: LaunchOptions, launch: LaunchStage) {
        self.model = model
        self.options = options
        self.launch = launch
    }

    func windowAppeared() {
        guard firstFrameMs == nil else { return }
        // The next main-loop turn: the content has been laid out and drawn by then.
        DispatchQueue.main.async {
            MainActor.assumeIsolated {
                guard self.firstFrameMs == nil else { return }
                self.firstFrameMs = Self.millisecondsSinceProcessStart()
                for waiter in self.frameWaiters { waiter.resume() }
                self.frameWaiters.removeAll()
            }
        }
    }

    func run() async {
        // A real host may first have to start on a slow machine. Each case holds its screen
        // still for two seconds after setting it up, so the cases get time of their own.
        let perCase = options.selfTestCases.map(Self.allowance).reduce(.zero, +)
        let limit: Duration = (options.demo ? .seconds(30) : .seconds(90)) + perCase
        let watchdog = Task { @MainActor in
            try? await Task.sleep(for: limit)
            if !Task.isCancelled {
                self.finish(problem: "timed out after \(limit) (\(self.lastCells()))")
            }
        }
        defer { watchdog.cancel() }

        await waitForFirstFrame()
        guard let session = await openSession() else { return }
        let before = session.transcript.cells.count
        do {
            _ = try await model.client.send(session.id, text: "Show me how to parse a number.")
        } catch {
            return finish(problem: "session.send failed: \(error)")
        }
        while !answered(session, before: before) {
            try? await Task.sleep(for: .milliseconds(20))
        }

        await settleSeen(session.id)
        // Let the last update settle, then do nothing for two seconds.
        try? await Task.sleep(for: .milliseconds(500))
        let host = options.demo ? nil : Self.hostPID()
        var idleKinds: [String] = []
        let idleStart = Date()
        model.eventTap = { events in
            let at = Int(Date().timeIntervalSince(idleStart) * 1000)
            idleKinds += events.map { "\(Self.kind($0))@\(at)ms" }
        }
        let batches = model.batchesApplied
        let app0 = Self.usage(of: getpid())
        let host0 = host.flatMap(Self.usage(of:))
        startCountingWakeups()
        try? await Task.sleep(for: .seconds(2))
        stopCountingWakeups()
        let app1 = Self.usage(of: getpid())
        let host1 = host.flatMap(Self.usage(of:))
        let idleUpdates = model.batchesApplied - batches
        model.eventTap = nil
        let cells = session.transcript.cells.count
        let termIdle = await terminalIdle(session)
        let jump = await jumpFromTop()
        let cases = await runCases(session)

        var shared = [
            ("first_frame_ms", number(firstFrameMs, digits: 0)),
            ("memory_mb", number(app1?.footprintMB, digits: 1)),
            ("launch_ms", number(launchMs, digits: 0)),
            ("launch_live", "\(launchLive)"),
        ]
        let switches = [
            ("switch_ms", switchMs), ("switch_back_ms", switchBackMs),
            ("switch_cold_ms", switchColdMs), ("switch_kept_ms", switchKeptMs),
        ]
        for case (let name, let ms?) in switches {
            shared.append((name, number(ms, digits: 0)))
        }
        if let history {
            shared += [
                ("history_cells", "\(history.cells)"),
                ("history_drift_pt", number(history.drift, digits: 1)),
                ("history_estimate_drift_pt", number(history.estimateDrift, digits: 1)),
                ("history_gap_frames", "\(history.gapFrames)"),
            ]
            if let p95 = history.pageMsP95 {
                shared.append(("history_page_ms_p95", number(p95, digits: 1)))
            }
            if let hitch = history.hitchMs {
                shared.append(("history_hitch_ms", number(hitch, digits: 1)))
            }
            shared.append(("history_cuts_main", "\(history.cutsMain)"))
            if let preload = history.preloadMs {
                shared.append(("history_preload_ms", number(preload, digits: 0)))
            }
        }
        if !cases.isEmpty {
            let list = cases.map { $0.json(quoted: quoted) }.joined(separator: ",")
            shared.append(("cases", "[" + list + "]"))
        }
        var own: [(String, String)] = []
        if switchMs != nil { own.append(("switch_reparsed", "\(switchReparsed)")) }
        if let switchKeptMovedPt {
            own.append(("switch_kept_moved_pt", number(switchKeptMovedPt, digits: 1)))
        }
        if let switchKeptDetail { own.append(("switch_kept_at", quoted(switchKeptDetail))) }
        if !switchNotShown.isEmpty {
            own.append(
                ("switch_not_shown", "[" + switchNotShown.map(quoted).joined(separator: ",") + "]"))
        }
        if let history {
            own += [
                ("history_frames", "\(history.frames)"), ("history_pages", "\(history.pages)"),
                ("history_moving_frames", "\(history.moving)"),
                ("history_stalled_frames", "\(history.stalled)"),
                ("history_irregular_frames", "\(history.irregular)"),
                ("history_held_frames", "\(history.held)"),
                ("history_pace_frames", "\(history.paceFrames)"),
                ("history_pace_pages", "\(history.pacePages)"),
                ("history_fast_gap_frames", "\(history.fastGapFrames)"),
                ("history_sentinels", "\(history.sentinels)"),
                ("history_sentinel_ms_max", number(history.sentinelMsMax, digits: 1)),
            ]
            if let at = history.driftAt { own.append(("history_drift_at", quoted(at))) }
            if let at = history.estimateDriftAt {
                own.append(("history_estimate_drift_at", quoted(at)))
            }
        }
        if !options.demo { own.append(("low_memory", model.env.info.lowMemory ? "true" : "false")) }
        // Times are held to their limits in a release build only; counts always.
        let times =
            Self.debugBuild
            || [
                (switchMs, Self.switchMaxMs), (switchBackMs, Self.switchBackMaxMs),
                (switchColdMs, Self.switchColdMaxMs), (switchKeptMs, Self.switchKeptMaxMs),
                (history?.hitchMs, Self.historyHitchMaxMs),
                (history?.sentinelMsMax, Self.historySentinelMaxMs),
            ].allSatisfy { ($0.0 ?? 0) <= $0.1 }
        report(
            shared + [
                ("footprint_mb", number(app1?.footprintMB, digits: 1)),
                ("host_footprint_mb", number(host1?.footprintMB, digits: 1)),
                ("idle_updates_2s", "\(idleUpdates)"),
                ("idle_events", "[" + idleKinds.map(quoted).joined(separator: ",") + "]"),
                ("idle_wakeups_2s", "\(wakeups)"),
                ("idle_input_events_2s", "\(inputEvents)"),
                ("idle_cpu_ms_2s", number(Self.cpuDelta(app0, app1), digits: 1)),
                ("host_idle_cpu_ms_2s", number(Self.cpuDelta(host0, host1), digits: 1)),
                ("cells", "\(cells)"),
                ("term_idle_updates_2s", "\(termIdle.count)"),
                ("term_idle_events", "[" + termIdle.kinds.map(quoted).joined(separator: ",") + "]"),
                ("jump_distance", number(jump.distance, digits: 1)),
                ("jump_pill", jump.pill ? "true" : "false"),
            ] + own,
            ok: idleUpdates == 0 && cells >= 2 && termIdle.count == 0 && jump.ok
                && cases.allSatisfy(\.ok) && times && switchReparsed == 0
                && (switchKeptMovedPt ?? 0) <= Self.keptMovedMaxPt
                && (history?.countsOK ?? true))
    }

    /// A debug build: its times are reported and not held to their limits, its counts still
    /// are (`low_view::selftest::Report::debug`). This app built for debugging, or a bundle
    /// whose helper is a debug build, which says so with `LOW_SELF_TEST_DEBUG=1`:
    /// `cargo xtask bundle-mac` builds the app for release always and `low` for debugging
    /// without `--release`, as CI's bundle is.
    nonisolated static let debugBuild: Bool = {
        #if DEBUG
            return true
        #else
            let set = ProcessInfo.processInfo.environment["LOW_SELF_TEST_DEBUG"] ?? ""
            return !set.isEmpty && set != "0"
        #endif
    }()

    /// The time a case may take on top of the run's own: a switch opens sessions of every
    /// size several times, and the history case scrolls through 5,005 cells a frame at a
    /// time.
    static func allowance(_ name: String) -> Duration {
        switch name {
        case "switch": .seconds(60)
        case "history": historyLimit + .seconds(30)
        default: .seconds(10)
        }
    }

    /// The session the test talks to, selected and shown in the window. `nil` once the
    /// problem is reported.
    private func openSession() async -> SessionModel? {
        if options.demo {
            // The fixture's newest session of its first project.
            await model.selectFirstSession()
            guard let id = model.selection, let session = model.sessions.model(for: id) else {
                finish(problem: "the fixture has no session to open")
                return nil
            }
            return session
        }
        guard let home = Self.prepared else {
            finish(
                problem: "the host was started without SelfTest.prepareHost(), so it would "
                    + "use the real LOW_HOME; not running")
            return nil
        }
        // `model.start()` ran before the test: the host has answered hello or is gone.
        guard case .connected = model.host, let hello = model.env.info.hello else {
            var problem = "the host did not answer hello"
            if case .disconnected(let reason, let tail) = model.host {
                problem += ": \(reason)" + tail.suffix(5).map { "\n  \($0)" }.joined()
            }
            finish(problem: problem)
            return nil
        }
        let paths = hello.paths
        guard [paths.config, paths.data, paths.state, paths.cache].allSatisfy(home.contains)
        else {
            finish(problem: "the host keeps its files in \(paths.state), not the test's LOW_HOME")
            return nil
        }
        do {
            model.route = .workspace
            let project = try await model.client.addProject(path: home.project.path)
            let opened = try await model.client.openSession(.new(project: project.id))
            await model.refreshProjects()
            await model.select(opened.id)
            if model.sessions.model(for: opened.id) == nil {
                // Not in the sidebar's list yet: attach it straight away.
                _ = try await model.sessions.show(opened.id, project: project.id)
            }
            guard model.selection == opened.id, let session = model.sessions.model(for: opened.id)
            else {
                finish(problem: "session \(opened.id) did not open in the window")
                return nil
            }
            return session
        } catch {
            finish(problem: "opening a session failed: \(error)")
            return nil
        }
    }

    /// The turn is over: the question and an answer arrived and nothing streams any more.
    /// (The question alone is not enough: a host may send it before the turn starts.)
    private func answered(_ session: SessionModel, before: Int) -> Bool {
        let cells = session.transcript.cells
        guard cells.count >= before + 2, !session.status.busy, cells.last?.streaming == false
        else { return false }
        return cells.suffix(cells.count - before).contains { $0.kind == .assistant }
    }

    /// The answer has been seen, and the host has said so. The app marks a finished turn
    /// seen once its window is key (`AppModel.isOnScreen`), and the host answers with an
    /// `idle` status. A window started from a terminal may become key only seconds later,
    /// so that status would land in an idle window: it is a change of state the turn
    /// caused, not an idle update. Mark it seen now and wait for the host's answer.
    private func settleSeen(_ id: SessionID) async {
        guard !options.demo else { return }
        var settled = false
        model.eventTap = { events in
            for case .app(.status(id, let status, _, _)) in events where status != .finished {
                settled = true
            }
        }
        defer { model.eventTap = nil }
        if model.sidebar.row(id)?.status == .finished || model.sidebar.row(id) == nil {
            try? await model.client.seen(id)
        } else {
            settled = true
        }
        let end = Date().addingTimeInterval(3)
        while !settled && Date() < end { try? await Task.sleep(for: .milliseconds(20)) }
    }

    /// The last cells, for a report that the answer never came.
    private func lastCells() -> String {
        guard let id = model.selection, let session = model.sessions.model(for: id) else {
            return "no session"
        }
        let cells = session.transcript.cells.suffix(3).map { cell in
            let text = cell.title.isEmpty ? cell.text : cell.title
            return "\(cell.kind.rawValue)" + (text.isEmpty ? "" : " \"\(text.prefix(80))\"")
        }
        let busy = session.status.busy ? "busy" : "idle"
        return "\(busy), last cells: " + (cells.isEmpty ? "none" : cells.joined(separator: ", "))
    }

    private func waitForFirstFrame() async {
        if firstFrameMs != nil { return }
        await withCheckedContinuation { frameWaiters.append($0) }
    }

    private func finish(problem: String) {
        report([("problem", quoted(problem))], ok: false)
    }

    private func report(_ fields: [(String, String)], ok: Bool) {
        guard !finished else { return }
        finished = true
        var head = [("ui", quoted("swiftui")), ("host", quoted(options.demo ? "fake" : "real"))]
        if options.demo { head.append(("fixture", quoted(options.fixture))) }
        if let home = Self.prepared {
            if ProcessInfo.processInfo.environment["LOW_SELF_TEST_KEEP"]?.isEmpty == false {
                head.append(("home", quoted(home.root.path)))
            } else {
                try? FileManager.default.removeItem(at: home.root)
            }
        }
        // The fields of `low_view::selftest::Report` first, then this app's own.
        let debug = Self.debugBuild ? [("debug", "true")] : []
        let all =
            [("ui", quoted("swiftui")), ("ok", ok ? "true" : "false")] + debug + fields
            + head.dropFirst()
        print("{" + all.map { "\(quoted($0.0)):\($0.1)" }.joined(separator: ",") + "}")
        fflush(stdout)
        exit(ok ? 0 : 1)
    }

    func quoted(_ s: String) -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = .withoutEscapingSlashes
        let data = (try? encoder.encode(s)) ?? Data("\"\"".utf8)
        return String(decoding: data, as: UTF8.self)
    }

    private func number(_ value: Double?, digits: Int) -> String {
        guard let value, value.isFinite else { return "null" }
        return String(format: "%.\(digits)f", value)
    }

    private func startCountingWakeups() {
        wakeups = 0
        inputEvents = 0
        let observer = CFRunLoopObserverCreateWithHandler(
            nil, CFRunLoopActivity.afterWaiting.rawValue, true, 0
        ) { [weak self] _, _ in
            MainActor.assumeIsolated { self?.wakeups += 1 }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        self.observer = observer
        eventMonitor = NSEvent.addLocalMonitorForEvents(matching: .any) { [weak self] event in
            MainActor.assumeIsolated { self?.inputEvents += 1 }
            return event
        }
    }

    private func stopCountingWakeups() {
        if let observer { CFRunLoopRemoveObserver(CFRunLoopGetMain(), observer, .commonModes) }
        observer = nil
        if let eventMonitor { NSEvent.removeMonitor(eventMonitor) }
        eventMonitor = nil
    }

    // MARK: Measurements

    /// Milliseconds since the kernel started this process (dyld and all).
    static func millisecondsSinceProcessStart() -> Double? {
        var info = kinfo_proc()
        var size = MemoryLayout<kinfo_proc>.stride
        var mib: [Int32] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()]
        guard sysctl(&mib, u_int(mib.count), &info, &size, nil, 0) == 0 else { return nil }
        let start = info.kp_proc.p_un.__p_starttime
        var now = timeval()
        gettimeofday(&now, nil)
        let ms = { (t: timeval) in Double(t.tv_sec) * 1000 + Double(t.tv_usec) / 1000 }
        return ms(now) - ms(start)
    }

    struct Usage {
        /// User and system time so far.
        var cpuMs: Double
        var footprintMB: Double
    }

    /// CPU time and physical footprint of a process: this one, or a child.
    static func usage(of pid: pid_t) -> Usage? {
        var info = rusage_info_v4()
        let result = withUnsafeMutablePointer(to: &info) { pointer in
            pointer.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) {
                proc_pid_rusage(pid, RUSAGE_INFO_V4, $0)
            }
        }
        guard result == 0 else { return nil }
        // The times are in Mach ticks: 1 ns on Intel, 125/3 ns on Apple silicon.
        var timebase = mach_timebase_info_data_t()
        mach_timebase_info(&timebase)
        let ticks = Double(info.ri_user_time) + Double(info.ri_system_time)
        let ns = ticks * Double(timebase.numer) / Double(timebase.denom)
        return Usage(cpuMs: ns / 1_000_000, footprintMB: Double(info.ri_phys_footprint) / 1_048_576)
    }

    static func cpuDelta(_ before: Usage?, _ after: Usage?) -> Double? {
        guard let before, let after else { return nil }
        return after.cpuMs - before.cpuMs
    }

    /// The `low` helper this app started: the newest child process of that name.
    static func hostPID() -> pid_t? {
        var pids = [pid_t](repeating: 0, count: 256)
        let size = Int32(MemoryLayout<pid_t>.stride * pids.count)
        let count = Int(proc_listchildpids(getpid(), &pids, size))
        guard count > 0 else { return nil }
        return pids.prefix(min(count, pids.count)).filter { $0 > 0 && processName($0) == "low" }
            .max()
    }

    static func processName(_ pid: pid_t) -> String {
        var name = [CChar](repeating: 0, count: 256)
        guard proc_name(pid, &name, UInt32(name.count)) > 0 else { return "" }
        let bytes = name.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }
        return String(decoding: bytes, as: UTF8.self)
    }
}

// MARK: The real host

/// The temporary LOW_HOME of a self-test against the real host.
struct SelfTestHome: Sendable {
    /// Everything the test made. Removed at the end, unless LOW_SELF_TEST_KEEP is set.
    let root: URL
    /// What LOW_HOME points at.
    let home: URL
    /// The folder the test opens as a project.
    let project: URL
    /// The mock model's replies, for `low host --mock`.
    let script: URL

    /// Whether `path`, as the host reports it, is inside this LOW_HOME.
    func contains(_ path: String) -> Bool {
        let prefixes = [home.path, home.resolvingSymlinksInPath().path]
        return prefixes.contains { path == $0 || path.hasPrefix($0 + "/") }
    }
}

extension SelfTest {
    /// The home `prepareHost()` made.
    private(set) static var prepared: SelfTestHome?

    /// What the mock model answers: some markdown, so the reply has several blocks.
    static let mockReply = """
        ## What LOW draws

        A reply with **bold**, *italic*, `code` and a list:

        - one
        - two

        ```swift
        let n = Int("42") ?? 0
        ```
        """

    /// For `--self-test` without `--demo`; call it before starting the host. It makes a
    /// temporary LOW_HOME (a config whose default model is the mock, a project folder and
    /// the mock model's script), points `LOW_HOME` at it for the host this process starts,
    /// keeps the host out of the keychain, and returns the arguments that go after
    /// `host --stdio`:
    ///
    ///     var arguments = ["host", "--stdio"]
    ///     if options.selfTest && !options.demo { arguments += try SelfTest.prepareHost() }
    static func prepareHost() throws -> [String] {
        if let prepared { return ["--mock", prepared.script.path] }
        let files = FileManager.default
        let root = files.temporaryDirectory.appendingPathComponent(
            "low-self-test-\(getpid())", isDirectory: true)
        try? files.removeItem(at: root)
        let home = SelfTestHome(
            root: root, home: root.appendingPathComponent("home", isDirectory: true),
            project: root.appendingPathComponent("project", isDirectory: true),
            script: root.appendingPathComponent("mock.jsonl"))
        let config = home.home.appendingPathComponent("config", isDirectory: true)
        try files.createDirectory(at: config, withIntermediateDirectories: true)
        try files.createDirectory(at: home.project, withIntermediateDirectories: true)
        // A default model, so the app opens on the workspace rather than onboarding.
        try Data("default_model = \"mock/self-test\"\n".utf8)
            .write(to: config.appendingPathComponent("config.toml"))
        try Data("# The self-test's project\n".utf8)
            .write(to: home.project.appendingPathComponent("README.md"))
        try mockScript().write(to: home.script)
        setenv("LOW_HOME", home.home.path, 1)
        // Keys in a file under LOW_HOME: no keychain prompt, no real key read.
        setenv("LOW_KEYCHAIN", "off", 1)
        prepared = home
        return ["--mock", home.script.path]
    }

    /// What `low host --mock` reads: JSON lines, first the model sessions open (the
    /// config's default, which reads images and PDFs), then one reply per model request: the answer the test waits
    /// for, then the background case's, which streams for about three seconds and answers
    /// any later request too.
    static func mockScript() throws -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.withoutEscapingSlashes, .sortedKeys]
        // It reads images and PDFs, for the attach case's message (plan-attachments 10).
        let model = Data(
            #"{"model":"mock/self-test","pdf":true,"vision":true,"window":200000}"#.utf8)
        let reply = try encoder.encode(["text": mockReply])
        let story = String(repeating: "Once there was a parser that read numbers. ", count: 12)
        let slow = try encoder.encode(
            BackgroundReply(text: story, chunk: 8, delayMs: 45, repeat: true))
        return [model, reply, slow].reduce(Data()) { $0 + $1 + Data("\n".utf8) }
    }

    /// The background case's reply: `text` in pieces of `chunk` bytes, `delay_ms` apart.
    private struct BackgroundReply: Encodable {
        var text: String
        var chunk: Int
        var delayMs: Int
        var `repeat`: Bool

        enum CodingKeys: String, CodingKey {
            case text, chunk
            case delayMs = "delay_ms"
            case `repeat`
        }
    }
}
