import AppKit
import Foundation
import LowClient
import LowModels
import LowProtocol
import LowUI

// The self-test's `switch` case: sessions of four sizes are saved in the test's project, the
// biggest shaped like R5K (`SwitchLog.Shape.long`: 715 turns, 5,005 cells), then each is
// shown in turn as a click in the sidebar shows it, three times round. From the second time
// its model is kept: the store keeps five, the test's own session among them, parked while
// another is on screen. Each switch is timed from the click to the first frame that shows
// the session (the transcript's last row made and its view at the end, or for a kept one
// left scrolled up, the row read at its top where it was), and watched for at least
// `switchWatch` for what it costs the main thread. Last, the long session is scrolled up by
// the wheel, left for another and shown again: it must come back where it was read.
//
// - `switch_ms`: the median of the switches to `big` (40 turns); at most
//   `low_view::selftest::SWITCH_MAX_MS`.
// - `switch_back_ms`: the median of the switches to `big` while it was kept; at most
//   `SWITCH_BACK_MAX_MS`.
// - `switch_cold_ms`: the first switch to the long session, which the host has not open:
//   from the click to content at its end; at most `SWITCH_COLD_MAX_MS` (the plan for
//   seamless history, G8).
// - `switch_kept_ms`: the median of the returns to the long session while it was kept, the
//   one left scrolled up among them, each to the first frame that shows it as it was left;
//   at most `SWITCH_KEPT_MAX_MS` (G6).
// - `switch_kept_moved_pt` (this app's own): how far the row read at the top of the long
//   session, left scrolled up, moved by its return; at most 1.
// - `switch_reparsed`: messages whose markdown a switch back to a kept session cut into
//   segments again (the same version of the same cell); 0 to pass.
//
// The times are held to their limits in a release build only (`SelfTest.debugBuild`).
//
// `LOW_SELF_TEST_SESSIONS` may name a folder of session logs (`*.jsonl`) to measure too
// (the five biggest): they are copied into the test's LOW_HOME, never read in place. With
// `LOW_SELF_TEST_SWITCH_LOG` set, each switch's numbers go to standard error.

/// One switch to a session, measured.
struct SwitchSample {
    var name = ""
    /// The session log's size.
    var bytes = 0
    /// Cells the transcript holds, the session's cells, and the transcript's rows.
    var cells = 0
    var total = 0
    var rows = 0
    /// `AppModel.select` returned: the host opened or attached it and the models hold it.
    var selectMs = 0.0
    /// The first frame committed that shows the session: its last row made and its view at
    /// the end, or the row read when it was left where it was; nil when none came within
    /// the watch.
    var frameMs: Double?
    /// The last frame within the watch that laid out, drew or moved anything.
    var settleMs = 0.0
    /// CPU time the main thread used from the click to the end of the watch.
    var cpuMs = 0.0
    /// Rows laid out, messages cut into segments (and of those, again), message bodies
    /// drawn.
    var built = 0
    var renders = 0
    var reparsed = 0
    var draws = 0
    /// Its model was kept from an earlier switch.
    var warm = false
    /// Why no frame showed it within the watch, in words.
    var why: String?
}

/// Where a self-test case saves sessions for the host to list: the test's project, and the
/// host's folder of its sessions.
struct SavedSessionsPlace {
    var project: ProjectID
    /// The project's folder, the sessions' working directory.
    var cwd: String
    var dir: URL
}

extension SelfTest {
    /// How long a switch is watched after the click.
    static let switchWatch: Duration = .milliseconds(1500)
    /// How long a switch is watched at most while it has not shown its session: a cold open
    /// of the long session on a debug build of the host.
    static let switchWatchMost: Duration = .seconds(8)
    /// Times round the sessions.
    static let switchRounds = 3

    /// The switch case: every session in turn, `switchRounds` times, the long session left
    /// scrolled up and shown again, then the self-test's own session again and two idle
    /// seconds.
    func switchCase(_ session: SessionModel) async -> SelfTestCase {
        model.route = .workspace
        model.setView(.rich, for: session.id)
        guard let place = savedSessionsPlace(of: session) else {
            return SelfTestCase(name: "switch", problem: "no project to save sessions in")
        }
        guard let probe else {
            return SelfTestCase(name: "switch", problem: "the transcript has no probe")
        }
        let saved: [(id: SessionID, name: String, bytes: Int)]
        do {
            saved = try Self.saveSwitchSessions(in: place.dir, cwd: place.cwd)
        } catch {
            return SelfTestCase(name: "switch", problem: "cannot save the sessions: \(error)")
        }
        if let problem = await listed(saved.map { (id: $0.id, name: $0.name) }, in: place.project) {
            return SelfTestCase(name: "switch", problem: problem)
        }
        // Five kept, also on a machine with 8 GB or less (CI's), which keeps one: the case
        // measures going back to kept sessions.
        let keep = model.sessions.keep
        model.sessions.keep = max(keep, SessionStore.keptSessions)
        defer { model.sessions.keep = keep }
        let log = ProcessInfo.processInfo.environment["LOW_SELF_TEST_SWITCH_LOG"] != nil
        var samples: [SwitchSample] = []
        for _ in 0..<Self.switchRounds {
            for s in saved {
                let warm = model.sessions.model(for: s.id) != nil
                var sample = await measureSwitch(to: s.id, probe: probe)
                sample.name = s.name
                sample.bytes = s.bytes
                sample.warm = warm
                samples.append(sample)
                if log { Self.log(sample) }
                if let why = sample.why {
                    Self.note(
                        "switch: \(s.name) (\(warm ? "kept" : "not kept")): \(why)", probe: probe)
                }
            }
        }
        // The long session left scrolled up, and shown again.
        var keptProblem: String?
        if let huge = saved.first(where: { $0.name == Self.switchHuge }),
            let other = saved.first(where: { $0.name == Self.switchBiggest })
        {
            let kept = await keptScrolledUp(huge.id, leaving: other.id, probe: probe)
            if var back = kept.sample {
                back.name = huge.name
                back.bytes = huge.bytes
                back.warm = true
                samples.append(back)
                if log { Self.log(back) }
            }
            switchKeptMovedPt = kept.moved
            keptProblem = kept.problem
        }
        // Back to the session the other cases use.
        await model.select(session.id)
        try? await Task.sleep(for: Self.settle)

        let big = samples.filter { $0.name == Self.switchBiggest }
        switchMs = Self.median(big.map { $0.frameMs ?? .infinity })
        // Back to a kept screen (L-04): the median of the warm switches to the biggest.
        switchBackMs = Self.median(big.filter(\.warm).map { $0.frameMs ?? .infinity })
        let huge = samples.filter { $0.name == Self.switchHuge }
        switchColdMs = huge.first { !$0.warm }.map { $0.frameMs ?? .infinity }
        switchKeptMs = Self.median(huge.filter(\.warm).map { $0.frameMs ?? .infinity })
        switchReparsed = samples.filter(\.warm).map(\.reparsed).reduce(0, +)
        // Every problem, none hiding another.
        var problems: [String] = []
        if let keptProblem { problems.append(keptProblem) }
        if let moved = switchKeptMovedPt, moved > Self.keptMovedMaxPt {
            problems.append(
                "the long session, left scrolled up, came back \(moved) pt away ("
                    + (switchKeptDetail ?? "") + ")")
        }
        switchNotShown = Self.notShown(samples)
        if !switchNotShown.isEmpty {
            problems.append("not shown in time: " + switchNotShown.joined(separator: "; "))
        }
        if let short = huge.first(where: { $0.total < Self.longMinCells }) {
            problems.append("the long session has \(short.total) cells, not \(Self.longMinCells)")
        }
        if !problems.isEmpty {
            return SelfTestCase(name: "switch", problem: problems.joined(separator: "; "))
        }
        return await hold()
    }

    /// The switches no frame showed within the watch, by session and whether it was kept,
    /// with how many and why the first was not: `switch_not_shown`. A median over them is
    /// not finite and is reported as null.
    static func notShown(_ samples: [SwitchSample]) -> [String] {
        var order: [String] = []
        var seen: [String: (count: Int, why: String?)] = [:]
        for s in samples where s.frameMs == nil {
            let key = "\(s.name) \(s.warm ? "kept" : "not kept")"
            if seen[key] == nil { order.append(key) }
            seen[key] = ((seen[key]?.count ?? 0) + 1, seen[key]?.why ?? s.why)
        }
        return order.map { key in
            let (count, why) = seen[key] ?? (0, nil)
            return key + (count > 1 ? " ×\(count)" : "") + (why.map { ": " + $0 } ?? "")
        }
    }

    /// The median, or nil for none.
    static func median(_ values: [Double]) -> Double? {
        let sorted = values.sorted()
        return sorted.isEmpty ? nil : sorted[sorted.count / 2]
    }

    /// The test's project and the folder the host lists its sessions from; nil when the
    /// session has no project or the host gave no paths.
    func savedSessionsPlace(of session: SessionModel) -> SavedSessionsPlace? {
        guard let project = model.sidebar.project(of: session.id),
            let path = model.sidebar.project(project)?.path,
            let state = model.env.info.hello?.paths.state
        else { return nil }
        let dir = URL(fileURLWithPath: state).appendingPathComponent("sessions")
            .appendingPathComponent(Self.projectKey(path))
        return SavedSessionsPlace(project: project, cwd: path, dir: dir)
    }

    /// The sessions list of `project` read again: why not every one of `sessions` is in it,
    /// or nil.
    func listed(_ sessions: [(id: SessionID, name: String)], in project: ProjectID) async
        -> String?
    {
        await model.refreshSessions(project)
        let listed = Set((model.sidebar.sessionsByProject[project] ?? []).map(\.id))
        let missing = sessions.filter { !listed.contains($0.id) }
        guard !missing.isEmpty else { return nil }
        return "not listed: " + missing.map(\.name).joined(separator: ", ")
    }

    /// Select `id` and watch the frames: when the transcript first shows the session, and
    /// when the last frame that laid out, drew or moved something came. Shown means its
    /// last row made and its view at the end; with `asLeft`, its view within a point of
    /// where it was left (`KeptPlace.moved`).
    private func measureSwitch(
        to id: SessionID, probe: TranscriptProbe, asLeft: KeptPlace? = nil
    ) async -> SwitchSample {
        var sample = SwitchSample()
        // Let the previous switch's work finish first.
        try? await Task.sleep(for: .milliseconds(300))
        probe.restart()
        let cpu0 = Self.mainThreadCPUMs()
        let start = DispatchTime.now()
        let ms = { Double(DispatchTime.now().uptimeNanoseconds - start.uptimeNanoseconds) / 1e6 }
        // A kept model shows on the first frame after the click, before the host answers.
        let kept = model.sessions.model(for: id)?.transcript
        var target = kept.map { ObjectIdentifier($0) }
        var lastRow = kept?.rows.last?.id
        var shown: Double?
        var lastChange = 0.0
        var seen = (built: 0, renders: 0, draws: 0, offset: -1.0)
        // After Core Animation's commit in each turn of the main loop: a frame went out.
        let observer = CFRunLoopObserverCreateWithHandler(
            nil, CFRunLoopActivity.beforeWaiting.rawValue, true, CFIndex.max
        ) { _, _ in
            MainActor.assumeIsolated {
                let now = ms()
                let draws = probe.draws.values.reduce(0, +)
                let changed = (probe.appearances, probe.renders, draws, probe.sample?.offset ?? -1)
                if changed != seen {
                    seen = changed
                    lastChange = now
                }
                guard shown == nil, let target, let s = probe.sampleBy[target] else { return }
                if let asLeft {
                    guard let back = self.keptPlace(target, probe: probe),
                        asLeft.moved(to: back).moved <= Self.keptMovedMaxPt
                    else { return }
                } else {
                    guard let lastRow,
                        probe.liveBy[target]?.contains(lastRow) == true
                            || probe.madeBy[target]?.contains(lastRow) == true,
                        s.distanceFromEnd <= 1, s.viewHeight > 0
                    else { return }
                }
                shown = now
            }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        // A window that does not draw (CI's) is laid out at the display's rate, as one that
        // draws is: else a kept screen shown again lays out no row in view.
        let pump = Timer(timeInterval: 1.0 / 60, repeats: true) { _ in
            MainActor.assumeIsolated { for window in NSApp.windows { Self.layOut(window) } }
        }
        RunLoop.main.add(pump, forMode: .common)
        await model.select(id)
        sample.selectMs = ms()
        if let transcript = model.sessions.model(for: id)?.transcript {
            target = ObjectIdentifier(transcript)
            lastRow = transcript.rows.last?.id
            sample.cells = transcript.cells.count
            sample.total = transcript.totalCells
            sample.rows = transcript.rows.count
        }
        try? await Task.sleep(until: .now + Self.switchWatch - .milliseconds(Int64(ms())))
        // Longer while it has not shown: a cold open on a slow host.
        let most = Double(Self.switchWatchMost.components.seconds) * 1000
        while shown == nil && ms() < most { try? await Task.sleep(for: .milliseconds(50)) }
        CFRunLoopRemoveObserver(CFRunLoopGetMain(), observer, .commonModes)
        pump.invalidate()
        if shown == nil, let target {
            sample.why = notShown(target, lastRow: lastRow, asLeft: asLeft, probe: probe)
        }
        sample.cpuMs = Self.mainThreadCPUMs() - cpu0
        sample.frameMs = shown
        sample.settleMs = lastChange
        sample.built = probe.appearances
        sample.renders = probe.renders
        sample.reparsed = probe.reparsed
        sample.draws = probe.draws.values.reduce(0, +)
        return sample
    }

    /// Why a switch was not seen showing its session: how far from where it was left, or
    /// whether its last row was laid out, how many rows were, and where the view was.
    private func notShown(
        _ target: ObjectIdentifier, lastRow: Int?, asLeft: KeptPlace?, probe: TranscriptProbe
    ) -> String {
        let f = { (v: Double) in String(format: "%.1f", v) }
        if let asLeft {
            guard let back = keptPlace(target, probe: probe) else { return "no scroll view" }
            let (moved, rows) = asLeft.moved(to: back)
            return "\(f(moved)) pt from where it was left, by \(rows) rows laid out both times"
        }
        let live = probe.liveBy[target] ?? []
        var out = "no rows"
        if let lastRow {
            out = "its last row \(lastRow) \(live.contains(lastRow) ? "laid out" : "not laid out")"
        }
        out += ", \(live.count) rows laid out"
        guard let s = probe.sampleBy[target] else { return out + ", never measured" }
        return out
            + ", the view's top at \(f(s.offset)), \(f(s.distanceFromEnd)) from the end of "
            + "\(f(s.contentHeight))"
    }

    /// Where a transcript's view is: the scroll view's offset, and the rows laid out with
    /// their tops in the view at that offset.
    struct KeptPlace {
        var offset: Double
        var tops: [Int: Double]

        /// How far `back` is from here (`HistoryMeter.placeMoved`), and by how many rows.
        func moved(to back: KeptPlace) -> (moved: Double, rows: Int) {
            HistoryMeter.placeMoved(
                left: tops, offset: offset, back: back.tops, offsetBack: back.offset)
        }

        var words: String {
            let rows = tops.sorted { $0.value < $1.value }.prefix(4)
                .map { "\($0.key)@\(String(format: "%.1f", $0.value))" }
            return "top at \(String(format: "%.1f", offset)), \(tops.count) rows laid out "
                + "(\(rows.joined(separator: " ")))"
        }
    }

    /// Where a transcript's view is now, by the scroll view its own view found; nil
    /// without one.
    func keptPlace(_ target: ObjectIdentifier, probe: TranscriptProbe) -> KeptPlace? {
        guard let scroll = probe.scrollView(of: target) else { return nil }
        let offset = Self.liveOffset(scroll)
        return KeptPlace(offset: offset, tops: probe.viewTops(of: target, offset: offset))
    }

    /// The long session is shown, scrolled up by the wheel, left for `other` for longer
    /// than a session left at its end waits to be cut back, and shown again. The return is
    /// measured as a switch to it as it was left; `moved` is how far it came back from
    /// where it was: by the rows laid out both times, else by the scroll view's offset.
    private func keptScrolledUp(
        _ id: SessionID, leaving other: SessionID, probe: TranscriptProbe
    ) async -> (sample: SwitchSample?, moved: Double?, problem: String?) {
        await model.select(id)
        try? await Task.sleep(for: Self.settle)
        guard let t = model.sessions.model(for: id)?.transcript else {
            return (nil, nil, "the long session has no model")
        }
        let target = ObjectIdentifier(t)
        guard let scroll = transcriptScrollView(of: target) else {
            return (
                nil, nil,
                "the long session's transcript has no scroll view in a window ("
                    + Self.found(probe.scrollView(of: target), target, probe: probe) + ")"
            )
        }
        // Up three turns of the wheel, as the window tests turn it, the window laid out
        // after each: off the end, and nowhere near the first cell held. Where the window
        // does not draw, rows below can come out shorter than estimated and undo a turn
        // (`TranscriptFollowTests`), so more while it still follows.
        let start = Self.liveOffset(scroll)
        for turn in 0..<12 where turn < 3 || t.follow.following {
            Self.wheel(scroll, up: Self.historyStep)
            Self.layOut(scroll)
            try? await Task.sleep(for: .milliseconds(50))
            Self.layOut(scroll)
        }
        await settled(t)
        Self.layOut(scroll)
        guard !t.follow.following else {
            Self.note("switch: the long session scrolled up", probe: probe)
            return (
                nil, nil,
                "the wheel did not take the long session off its end (its top "
                    + "\(String(format: "%.1f", start)) → "
                    + Self.found(scroll, target, probe: probe) + ")"
            )
        }
        guard let left = keptPlace(target, probe: probe) else {
            return (nil, nil, "the long session's scroll view left its window")
        }

        await model.select(other)
        try? await Task.sleep(for: .milliseconds(900))
        let back = await measureSwitch(to: id, probe: probe, asLeft: left)
        guard let now = keptPlace(target, probe: probe) else {
            return (back, nil, "the long session's scroll view did not come back")
        }
        let (moved, rows) = left.moved(to: now)
        switchKeptDetail =
            "left: \(left.words); back: \(now.words); \(rows) rows laid out both times"
        if moved > Self.keptMovedMaxPt {
            Self.note("switch: the long session came back \(moved) pt away", probe: probe)
        }
        return (back, moved, nil)
    }

    /// Until no page of earlier cells is on its way and the view stood still (a page's
    /// rebase holds the place read for up to a second): at most a few seconds. The window
    /// is laid out meanwhile, as a window that draws would be.
    func settled(_ t: TranscriptModel) async {
        try? await Task.sleep(for: Self.settle)
        let end = Date().addingTimeInterval(5)
        while t.isLoadingEarlier && Date() < end {
            try? await Task.sleep(for: .milliseconds(20))
        }
        try? await Task.sleep(for: .milliseconds(300))
        guard let scroll = probe?.scrollView(of: ObjectIdentifier(t)) else { return }
        var last = Self.liveOffset(scroll)
        var still = 0
        let quiet = Date().addingTimeInterval(3)
        while still < 6 && Date() < quiet {
            Self.layOut(scroll)
            try? await Task.sleep(for: .milliseconds(50))
            let now = Self.liveOffset(scroll)
            still = abs(now - last) < 0.5 ? still + 1 : 0
            last = now
        }
    }

    /// User and system time of the calling thread (the main thread), in milliseconds.
    static func mainThreadCPUMs() -> Double {
        var info = thread_basic_info()
        var count = mach_msg_type_number_t(
            MemoryLayout<thread_basic_info_data_t>.size / MemoryLayout<integer_t>.size)
        let thread = pthread_mach_thread_np(pthread_self())
        let result = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                thread_info(thread, thread_flavor_t(THREAD_BASIC_INFO), $0, &count)
            }
        }
        guard result == KERN_SUCCESS else { return 0 }
        let t = { (v: time_value_t) in Double(v.seconds) * 1000 + Double(v.microseconds) / 1000 }
        return t(info.user_time) + t(info.system_time)
    }

    private static func log(_ s: SwitchSample) {
        let f = { (v: Double) in String(format: "%.1f", v) }
        let line =
            "switch \(s.name) \(s.warm ? "warm" : "cold") \(s.bytes / 1024) KB cells \(s.cells) "
            + "of \(s.total) rows \(s.rows): cpu \(f(s.cpuMs)) ms, select \(f(s.selectMs)) ms, "
            + "frame \(s.frameMs.map(f) ?? "-") ms, settle \(f(s.settleMs)) ms, built "
            + "\(s.built), renders \(s.renders), reparsed \(s.reparsed), draws \(s.draws)\n"
        FileHandle.standardError.write(Data(line.utf8))
    }

    /// The name of the biggest session of the first three, whose switches `switch_ms` and
    /// `switch_back_ms` report.
    static let switchBiggest = "big"
    /// The long session's name, whose switches `switch_cold_ms` and `switch_kept_ms` report.
    static let switchHuge = "huge"
    /// The long session's turns: R5K, 5,005 cells (`low_view::sample::long_session(715)`).
    static let longTurns = 715
    /// The fewest cells the long session must replay to (the plan for seamless history, 2).
    static let longMinCells = 5000
    /// The most the row read may move when a kept session comes back.
    static let keptMovedMaxPt = 1.0
    /// The most `switch_ms` may be (`low_view::selftest::SWITCH_MAX_MS`).
    static let switchMaxMs = 150.0
    /// The most `switch_cold_ms` may be (`low_view::selftest::SWITCH_COLD_MAX_MS`).
    static let switchColdMaxMs = 250.0
    /// The most `switch_kept_ms` may be (`low_view::selftest::SWITCH_KEPT_MAX_MS`).
    static let switchKeptMaxMs = 50.0

    /// `engine::project_key`: the folder a project's sessions are saved in.
    static func projectKey(_ path: String) -> String {
        String(
            String.UnicodeScalarView(
                path.unicodeScalars.map { c in
                    c.isASCII && (CharacterSet.alphanumerics.contains(c) || c == "." || c == "_")
                        ? c : "-"
                }))
    }

    /// Save the case's sessions (and those of `LOW_SELF_TEST_SESSIONS`) in `dir`, smallest
    /// first.
    static func saveSwitchSessions(in dir: URL, cwd: String) throws -> [(
        id: SessionID, name: String, bytes: Int
    )] {
        let files = FileManager.default
        try files.createDirectory(at: dir, withIntermediateDirectories: true)
        var out: [(id: SessionID, name: String, bytes: Int)] = []
        let sizes: [(String, Int, SwitchLog.Shape)] = [
            ("small", 2, .work(rounds: 4)), ("medium", 12, .work(rounds: 4)),
            (switchBiggest, 40, .work(rounds: 4)), (switchHuge, longTurns, .long),
        ]
        for (n, (name, turns, shape)) in sizes.enumerated() {
            let id = "20260101-000\(n)-switch"
            let log = SwitchLog.make(id: id, cwd: cwd, turns: turns, shape: shape)
            try log.write(to: dir.appendingPathComponent("\(id).jsonl"))
            out.append((SessionID(id), name, log.count))
        }
        if let extra = ProcessInfo.processInfo.environment["LOW_SELF_TEST_SESSIONS"],
            !extra.isEmpty
        {
            let from = URL(fileURLWithPath: extra, isDirectory: true)
            let logs = try files.contentsOfDirectory(at: from, includingPropertiesForKeys: nil)
                .filter { $0.pathExtension == "jsonl" }
            // The five biggest.
            let sized = try logs.map { ($0, try Data(contentsOf: $0).count) }
            for log in sized.sorted(by: { $0.1 > $1.1 }).prefix(5).map(\.0) {
                let data = try Data(contentsOf: log)
                let id = log.deletingPathExtension().lastPathComponent
                try data.write(to: dir.appendingPathComponent(log.lastPathComponent))
                out.append((SessionID(id), id, data.count))
            }
            out.sort { $0.bytes < $1.bytes }
        }
        return out
    }
}

/// A saved session the self-test writes for the host to list and open: `turns` turns of
/// one shape.
enum SwitchLog {
    /// What each turn holds.
    enum Shape {
        /// A question, then `rounds` rounds of a note and three tool calls with their results
        /// (the first with reasoning and markdown: a heading, a list, a table, code), and a
        /// closing answer with more code. With 4 rounds, 19 cells a turn.
        case work(rounds: Int)
        /// R5K's turn (`low_view::sample::long_session`): a question; an answer with
        /// reasoning, one sentence and three tool calls (`read`, `grep`, `bash`); their
        /// three results of 60 lines each; and a final answer of about 1 KB of markdown
        /// with a code block and a table. 7 cells a turn, so 715 turns are 5,005 cells.
        case long
    }

    static func make(
        id: String, cwd: String, turns: Int, shape: Shape = .work(rounds: 4),
        title: String? = nil
    ) -> Data {
        var lines: [[String: Any]] = [
            [
                "t": "session", "v": 1, "id": id, "cwd": cwd, "created": "2026-01-01 00:00",
                "model": "mock/self-test", "low": "0.1.0",
            ],
            ["t": "title", "title": title ?? "Switch \(turns)"],
        ]
        var item = 0
        func next() -> Int {
            item += 1
            return item
        }
        for turn in 1...turns {
            switch shape {
            case .work(let rounds): lines += work(turn, rounds: rounds, next: next)
            case .long: lines += long(turn, next: next)
            }
            lines.append([
                "t": "turn",
                "stats": [
                    "usage": ["input": 4000, "cache_read": 3000, "cache_write": 0, "output": 600],
                    "read_ms": 100.0, "gen_ms": 900.0, "wall_ms": 1500, "tool_ms": 240,
                    "requests": 2,
                ],
            ])
        }
        var data = Data()
        for line in lines {
            if let json = try? JSONSerialization.data(withJSONObject: line, options: [.sortedKeys])
            {
                data += json + Data("\n".utf8)
            }
        }
        return data
    }

    /// A turn of `Shape.work`.
    private static func work(_ turn: Int, rounds: Int, next: () -> Int) -> [[String: Any]] {
        var lines: [[String: Any]] = []
        lines.append(
            message(
                next(), turn: turn, origin: "user", role: "user",
                [
                    [
                        "type": "text",
                        "text": "Question \(turn): how does the parser read part \(turn)?",
                    ]
                ]))
        // `rounds` rounds of a short note and three tool calls, as an agent works through a
        // task: the transcript folds them into steps.
        for round in 0..<rounds {
            let calls = [
                (
                    "read", ["path": "src/part_\(turn)_\(round).rs"],
                    "read src/part_\(turn)_\(round).rs",
                    code(turn + round, lines: 60)
                ),
                (
                    "bash", ["command": "cargo test -p parser part_\(turn)_\(round)"],
                    "bash cargo test -p parser part_\(turn)_\(round)",
                    output(turn, lines: 40, prefix: "test part_\(turn)_\(round)")
                ),
                (
                    "grep", ["pattern": "fn read_\(turn)", "path": "src"],
                    "grep fn read_\(turn) src",
                    output(turn + round, lines: 12, prefix: "src/part_\(turn).rs")
                ),
            ].enumerated().map { i, c in
                Call(
                    id: "call_\(turn)_\(round)_\(i)", name: c.0, input: c.1, title: c.2,
                    result: c.3)
            }
            var content: [[String: Any]] = []
            if round == 0 {
                content.append(thinking(prose(turn, words: 60)))
                content.append(["type": "text", "text": markdown(turn)])
            } else {
                content.append(["type": "text", "text": prose(turn + round, words: 18)])
            }
            lines += step(turn, content, calls, next: next)
        }
        lines.append(
            message(
                next(), turn: turn, origin: "assistant", role: "assistant",
                [["type": "text", "text": closing(turn)]]))
        return lines
    }

    /// A turn of `Shape.long`, as `low_view::sample::long_session` makes it.
    private static func long(_ turn: Int, next: () -> Int) -> [[String: Any]] {
        let m = turn % 37
        var lines: [[String: Any]] = []
        lines.append(
            message(
                next(), turn: turn, origin: "user", role: "user",
                [
                    [
                        "type": "text",
                        "text": "Turn \(turn): the parser in src/m\(m)/mod.rs rejects nested "
                            + "groups. Find why and fix it.",
                    ]
                ]))
        let inputs: [(String, [String: String], String)] = [
            ("read", ["path": "src/m\(m)/mod.rs"], "read src/m\(m)/mod.rs"),
            ("grep", ["pattern": "parse_group", "path": "src"], "grep parse_group src"),
            ("bash", ["command": "cargo test m\(m)::groups"], "bash cargo test m\(m)::groups"),
        ]
        let calls = inputs.enumerated().map { k, c in
            let result = (0..<60).map { i in
                "src/m\(m)/part\(k).rs:\(100 + i):    let node_\(i) = "
                    + "parse_group(&tokens[\(i)..\(i + 8)], depth + \(k))?;"
            }.joined(separator: "\n")
            return Call(id: "toolu_\(turn)_\(k)", name: c.0, input: c.1, title: c.2, result: result)
        }
        let content: [[String: Any]] = [
            thinking(
                "The failure is in turn \(turn)'s module, m\(m). Nested groups go through "
                    + "parse_group twice, so the depth it passes down matters. Read the module "
                    + "first, then find every caller, then run its tests to see the failure."),
            ["type": "text", "text": "I'll read the parser, find its callers and run its tests."],
        ]
        lines += step(turn, content, calls, next: next)
        lines.append(
            message(
                next(), turn: turn, origin: "assistant", role: "assistant",
                [["type": "text", "text": longAnswer(turn, m)]]))
        return lines
    }

    /// A tool call as the log keeps it: the call, its summary's title and its result.
    private struct Call {
        var id: String
        var name: String
        var input: [String: String]
        var title: String
        var result: String
    }

    /// An answer that calls tools, their summaries, and the message of their results.
    private static func step(
        _ turn: Int, _ content: [[String: Any]], _ calls: [Call], next: () -> Int
    ) -> [[String: Any]] {
        let answer = next()
        var all = content
        for call in calls {
            all.append(["type": "tool_use", "id": call.id, "name": call.name, "input": call.input])
        }
        var lines = [message(answer, turn: turn, origin: "assistant", role: "assistant", all)]
        for call in calls {
            lines.append([
                "t": "tool", "item": answer, "call": call.id,
                "summary": [
                    "ok": true, "title": call.title, "detail": "60 lines", "tokens": 400,
                    "elapsed_ms": 120,
                ],
            ])
        }
        lines.append(
            message(
                next(), turn: turn, origin: "tool_results", role: "user",
                calls.map { result($0.id, $0.result) }))
        return lines
    }

    private static func message(
        _ id: Int, turn: Int, origin: String, role: String, _ content: [[String: Any]]
    ) -> [String: Any] {
        [
            "t": "item",
            "item": [
                "id": id, "epoch": 0, "turn": turn, "origin": origin,
                "message": ["role": role, "content": content],
                "tokens": ["n": 400, "exact": false],
            ],
        ]
    }

    /// A reasoning block. The log must name the provider that made it (`origin`): a block
    /// without one does not read, and the host drops the whole message.
    private static func thinking(_ text: String) -> [String: Any] {
        ["type": "thinking", "text": text, "origin": "anthropic"]
    }

    private static func result(_ call: String, _ text: String) -> [String: Any] {
        [
            "type": "tool_result", "tool_use_id": call,
            "content": [["type": "text", "text": text]], "is_error": false,
        ]
    }

    private static func prose(_ turn: Int, words: Int) -> String {
        let vocabulary = [
            "the", "parser", "reads", "each", "token", "and", "keeps", "its", "place", "so",
            "that", "a", "number", "with", "digits", "after", "point", "comes", "out", "whole",
        ]
        return (0..<words).map { vocabulary[($0 * 7 + turn) % vocabulary.count] }
            .joined(separator: " ") + "."
    }

    private static func markdown(_ turn: Int) -> String {
        """
        ## Part \(turn): reading numbers

        \(prose(turn, words: 90)) It uses **bold** words, *italic* ones and `inline code`.

        \(prose(turn + 1, words: 70))

        - The first step reads the sign, if there is one.
        - The second reads the digits, \(prose(turn, words: 12))
        - The third reads the fraction and the exponent.
          - A nested point about exponents.

        | Input | Output | Note |
        | --- | --- | --- |
        | `42` | 42 | plain |
        | `-3.5` | -3.5 | signed |
        | `1e9` | 1000000000 | exponent |

        ```rust
        \(code(turn, lines: 30))
        ```

        > \(prose(turn + 2, words: 30))

        \(prose(turn + 3, words: 80))
        """
    }

    private static func closing(_ turn: Int) -> String {
        """
        The tests pass. Here is the change for part \(turn):

        ```swift
        \(code(turn, lines: 24).replacingOccurrences(of: "fn ", with: "func "))
        ```

        1. \(prose(turn, words: 20))
        2. \(prose(turn + 1, words: 20))
        3. \(prose(turn + 2, words: 20))

        \(prose(turn + 4, words: 60))
        """
    }

    /// The final answer of a `Shape.long` turn: about 1 KB of markdown with a list, a code
    /// block and a table, as `low_view::sample::long_session` writes it.
    private static func longAnswer(_ turn: Int, _ m: Int) -> String {
        """
        The nested group failed in `m\(m)` because `parse_group` returned at the first \
        closing bracket of the inner group, so the outer group saw its own end too early \
        (turn \(turn)).

        ## What changed

        - `parse_group` counts depth and returns at the bracket that closes its own group.
        - The error names the line and column of the bracket that was never closed.
        - A test covers groups three deep.

        ```rust
        fn parse_group(tokens: &[Token], depth: usize) -> Result<Node, ParseError> {
            let mut open = 0;
            for (at, token) in tokens.iter().enumerate() {
                match token {
                    Token::Open => open += 1,
                    Token::Close if open == 0 => return Ok(Node::group(&tokens[..at], depth)),
                    Token::Close => open -= 1,
                    _ => {}
                }
            }
            Err(ParseError::unclosed(tokens, depth))
        }
        ```

        | Case | Before | After |
        |---|---|---|
        | `(a)` | ok | ok |
        | `((a))` | failed | ok |
        | `(((a)))` | failed | ok |
        | `((a)` | panicked | error at 1:1 |

        All \(200 + turn % 50) tests pass, including the three new ones in `tests/groups.rs`.
        """
    }

    private static func code(_ turn: Int, lines: Int) -> String {
        (0..<lines).map { i in
            switch i % 6 {
            case 0: "// Step \(i) of part \(turn): read what comes next."
            case 1: "fn read_\(turn)_\(i)(input: &str) -> Option<i64> {"
            case 2: "    let digits = input.chars().take_while(|c| c.is_ascii_digit());"
            case 3: "    let value: i64 = digits.collect::<String>().parse().ok()?;"
            case 4: "    Some(value * \(i + 1) + \(turn))"
            default: "}"
            }
        }.joined(separator: "\n")
    }

    private static func output(_ turn: Int, lines: Int, prefix: String) -> String {
        (0..<lines).map { "\(prefix)::case_\($0) ... ok (\(($0 * 13 + turn) % 97) ms)" }
            .joined(separator: "\n") + "\n\ntest result: ok. \(lines) passed; 0 failed"
    }
}
