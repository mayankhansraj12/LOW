import AppKit
import Darwin
import Foundation
import LowModels
import LowProtocol

/// `--demo --self-test`: open the window, replay the fixture's turn, then measure two idle
/// seconds, print one line of JSON and exit, 0 when nothing happened while idle and the
/// answer arrived. (Package B1 runs it against the real host with a mock model and adds the
/// host's numbers, which are `null` here.)
///
/// - `first_frame_ms`: process start to the first main-loop turn after the window's
///   content appeared.
/// - `footprint_mb`: physical footprint (what Activity Monitor shows as Memory).
/// - `idle_updates_2s`: host event batches the app applied while idle. Must be 0.
/// - `idle_wakeups_2s`: times the main thread woke up while idle (the sleep that ends the
///   window counts once).
/// - `idle_input_events_2s`: input the app received meanwhile (the pointer moving over
///   the window wakes it legitimately; the egui self-test reports the same).
/// - `idle_cpu_ms_2s`: CPU time the process used while idle.
@MainActor final class SelfTest {
    private let model: AppModel
    private let options: LaunchOptions
    private var firstFrameMs: Double?
    private var frameWaiters: [CheckedContinuation<Void, Never>] = []
    private var wakeups = 0
    private var inputEvents = 0
    private var observer: CFRunLoopObserver?
    private var eventMonitor: Any?
    private var finished = false

    init(model: AppModel, options: LaunchOptions) {
        self.model = model
        self.options = options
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
        let watchdog = Task { @MainActor in
            try? await Task.sleep(for: .seconds(30))
            if !Task.isCancelled { self.finish(problem: "timed out after 30 s") }
        }
        defer { watchdog.cancel() }

        await waitForFirstFrame()
        await model.selectFirstSession()
        guard let id = model.selection, let session = model.sessions.model(for: id) else {
            return finish(problem: "the fixture has no session to open")
        }
        let before = session.transcript.cells.count
        do {
            try await session.composer.send("Show me how to parse a number.")
        } catch {
            return finish(problem: "session.send failed: \(error)")
        }
        while !answered(session, before: before) {
            try? await Task.sleep(for: .milliseconds(20))
        }

        // Let the last update settle, then do nothing for two seconds.
        try? await Task.sleep(for: .milliseconds(500))
        let batches = model.batchesApplied
        let cpu = Self.cpuMilliseconds()
        startCountingWakeups()
        try? await Task.sleep(for: .seconds(2))
        stopCountingWakeups()
        let idleUpdates = model.batchesApplied - batches
        let idleCPU = Self.cpuMilliseconds() - cpu
        let cells = session.transcript.cells.count

        report(
            [
                ("first_frame_ms", number(firstFrameMs, digits: 0)),
                ("footprint_mb", number(Self.footprintMB(), digits: 1)),
                ("host_footprint_mb", "null"),
                ("idle_updates_2s", "\(idleUpdates)"),
                ("idle_wakeups_2s", "\(wakeups)"),
                ("idle_input_events_2s", "\(inputEvents)"),
                ("idle_cpu_ms_2s", number(idleCPU, digits: 1)),
                ("host_idle_cpu_ms_2s", "null"),
                ("cells", "\(cells)"),
            ], ok: idleUpdates == 0 && cells >= 2)
    }

    private func answered(_ session: SessionModel, before: Int) -> Bool {
        session.transcript.cells.count > before && !session.status.busy
            && session.transcript.cells.last?.streaming == false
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
        let head = [
            ("ui", quoted("swiftui")), ("host", quoted("fake")),
            ("fixture", quoted(options.fixture)),
        ]
        let all = head + fields + [("ok", ok ? "true" : "false")]
        print("{" + all.map { "\(quoted($0.0)):\($0.1)" }.joined(separator: ",") + "}")
        fflush(stdout)
        exit(ok ? 0 : 1)
    }

    private func quoted(_ s: String) -> String {
        let data = (try? JSONEncoder().encode(s)) ?? Data("\"\"".utf8)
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

    /// User and system CPU time of this process.
    static func cpuMilliseconds() -> Double {
        var usage = rusage()
        getrusage(RUSAGE_SELF, &usage)
        let ms = { (t: timeval) in Double(t.tv_sec) * 1000 + Double(t.tv_usec) / 1000 }
        return ms(usage.ru_utime) + ms(usage.ru_stime)
    }

    /// Physical footprint in MB.
    static func footprintMB() -> Double? {
        var info = rusage_info_v4()
        let result = withUnsafeMutablePointer(to: &info) { pointer in
            pointer.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) {
                proc_pid_rusage(getpid(), RUSAGE_INFO_V4, $0)
            }
        }
        guard result == 0 else { return nil }
        return Double(info.ri_phys_footprint) / 1_048_576
    }
}
