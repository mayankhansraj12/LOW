import AppKit
import Foundation
import LowClient
import LowModels
import LowProtocol
import LowUI

// The self-test's `switch` case: sessions of three sizes are saved in the test's project,
// then each is shown in turn as a click in the sidebar shows it, three times round (from
// the second time its model is kept, the store keeping three). Each switch is timed from
// the click to the first frame with the transcript's last row made and its view at the
// end, and watched for `switchWatch` for what it costs the main thread.
//
// - `switch_ms`: the median of the switches to the biggest session; at most
//   `low_view::selftest::SWITCH_MAX_MS`.
// - `switch_reparsed`: messages whose markdown a switch back to a kept session cut into
//   segments again (the same version of the same cell); 0 to pass.
//
// `LOW_SELF_TEST_SESSIONS` may name a folder of session logs (`*.jsonl`) to measure too
// (the five biggest): they are copied into the test's LOW_HOME, never read in place. With
// `LOW_SELF_TEST_SWITCH_LOG` set, each switch's numbers go to standard error.

/// One switch to a session, measured.
struct SwitchSample {
    var name = ""
    /// The session log's size.
    var bytes = 0
    /// Cells the transcript holds, and its rows.
    var cells = 0
    var rows = 0
    /// `AppModel.select` returned: the host opened or attached it and the models hold it.
    var selectMs = 0.0
    /// The first frame committed with the transcript's last row made and its view at the
    /// end; nil when none came within `switchWatch`.
    var frameMs: Double?
    /// The last frame within `switchWatch` that laid out, drew or moved anything.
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
}

extension SelfTest {
    /// How long a switch is watched after the click.
    static let switchWatch: Duration = .milliseconds(1500)
    /// Times round the sessions.
    static let switchRounds = 3

    /// The switch case: every session in turn, `switchRounds` times, then the self-test's
    /// own session again and two idle seconds.
    func switchCase(_ session: SessionModel) async -> SelfTestCase {
        model.route = .workspace
        model.setView(.rich, for: session.id)
        guard let project = model.sidebar.project(of: session.id),
            let path = model.sidebar.project(project)?.path,
            let state = model.env.info.hello?.paths.state
        else { return SelfTestCase(name: "switch", problem: "no project to save sessions in") }
        guard let probe else {
            return SelfTestCase(name: "switch", problem: "the transcript has no probe")
        }
        let dir = URL(fileURLWithPath: state).appendingPathComponent("sessions")
            .appendingPathComponent(Self.projectKey(path))
        let saved: [(id: SessionID, name: String, bytes: Int)]
        do {
            saved = try Self.saveSwitchSessions(in: dir, cwd: path)
        } catch {
            return SelfTestCase(name: "switch", problem: "cannot save the sessions: \(error)")
        }
        await model.refreshSessions(project)
        let listed = Set((model.sidebar.sessionsByProject[project] ?? []).map(\.id))
        let missing = saved.filter { !listed.contains($0.id) }
        guard missing.isEmpty else {
            let names = missing.map(\.name).joined(separator: ", ")
            return SelfTestCase(name: "switch", problem: "not listed: \(names)")
        }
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
            }
        }
        // Back to the session the other cases use.
        await model.select(session.id)
        try? await Task.sleep(for: Self.settle)
        let big = samples.filter { $0.name == Self.switchBiggest }
            .map { $0.frameMs ?? .infinity }.sorted()
        switchMs = big.isEmpty ? nil : big[big.count / 2]
        // Back to a kept screen (L-04): the median of the warm switches to the biggest.
        let back = samples.filter { $0.name == Self.switchBiggest && $0.warm }
            .map { $0.frameMs ?? .infinity }.sorted()
        switchBackMs = back.isEmpty ? nil : back[back.count / 2]
        switchReparsed = samples.filter(\.warm).map(\.reparsed).reduce(0, +)
        if let failed = samples.first(where: { $0.frameMs == nil }) {
            return SelfTestCase(
                name: "switch", problem: "\(failed.name) did not show its end in time")
        }
        return await hold()
    }

    /// Select `id` and watch the frames: when the transcript first shows its end, and
    /// when the last frame that laid out, drew or moved something came.
    private func measureSwitch(to id: SessionID, probe: TranscriptProbe) async -> SwitchSample {
        var sample = SwitchSample()
        // Let the previous switch's work finish first.
        try? await Task.sleep(for: .milliseconds(300))
        probe.restart()
        let cpu0 = Self.mainThreadCPUMs()
        let start = DispatchTime.now()
        let ms = { Double(DispatchTime.now().uptimeNanoseconds - start.uptimeNanoseconds) / 1e6 }
        var target: ObjectIdentifier?
        var lastRow: Int?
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
                guard shown == nil, let target, let lastRow,
                    probe.liveBy[target]?.contains(lastRow) == true
                        || probe.madeBy[target]?.contains(lastRow) == true,
                    let s = probe.sampleBy[target],
                    s.distanceFromEnd <= 1, s.viewHeight > 0
                else { return }
                shown = now
            }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        await model.select(id)
        sample.selectMs = ms()
        if let transcript = model.sessions.model(for: id)?.transcript {
            target = ObjectIdentifier(transcript)
            lastRow = transcript.rows.last?.id
            sample.cells = transcript.cells.count
            sample.rows = transcript.rows.count
        }
        try? await Task.sleep(until: .now + Self.switchWatch - .milliseconds(Int64(ms())))
        CFRunLoopRemoveObserver(CFRunLoopGetMain(), observer, .commonModes)
        sample.cpuMs = Self.mainThreadCPUMs() - cpu0
        sample.frameMs = shown
        sample.settleMs = lastChange
        sample.built = probe.appearances
        sample.renders = probe.renders
        sample.reparsed = probe.reparsed
        sample.draws = probe.draws.values.reduce(0, +)
        return sample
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
            + "rows \(s.rows): cpu \(f(s.cpuMs)) ms, select \(f(s.selectMs)) ms, frame "
            + "\(s.frameMs.map(f) ?? "-") ms, settle \(f(s.settleMs)) ms, built \(s.built), "
            + "renders \(s.renders), reparsed \(s.reparsed), draws \(s.draws)\n"
        FileHandle.standardError.write(Data(line.utf8))
    }

    /// The name of the biggest session the case saves, whose switches `switch_ms` reports.
    static let switchBiggest = "big"
    /// The most `switch_ms` may be (`low_view::selftest::SWITCH_MAX_MS`).
    static let switchMaxMs = 150.0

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
        for (n, (name, turns)) in [("small", 2), ("medium", 12), (switchBiggest, 40)]
            .enumerated()
        {
            let id = "20260101-000\(n)-switch"
            let log = SwitchLog.make(id: id, cwd: cwd, turns: turns)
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

/// A saved session the switch case writes: `turns` turns, each a question, then `rounds`
/// rounds of a note and three tool calls with their results (the first with reasoning and
/// markdown: a heading, a list, a table, code), and a closing answer with more code.
enum SwitchLog {
    static func make(id: String, cwd: String, turns: Int, rounds: Int = 4) -> Data {
        var lines: [[String: Any]] = [
            [
                "t": "session", "v": 1, "id": id, "cwd": cwd, "created": "2026-01-01 00:00",
                "model": "mock/self-test", "low": "0.1.0",
            ],
            ["t": "title", "title": "Switch \(turns)"],
        ]
        var item = 0
        func next() -> Int {
            item += 1
            return item
        }
        for turn in 1...turns {
            lines.append(
                message(
                    next(), turn: turn, origin: "user", role: "user",
                    [
                        [
                            "type": "text",
                            "text": "Question \(turn): how does the parser read part \(turn)?",
                        ]
                    ]))
            // `rounds` rounds of a short note and three tool calls, as an agent works
            // through a task: the transcript folds them into steps.
            for round in 0..<rounds {
                let answer = next()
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
                ].enumerated().map { i, c in ("call_\(turn)_\(round)_\(i)", c.0, c.1, c.2, c.3) }
                var content: [[String: Any]] = []
                if round == 0 {
                    content.append(["type": "thinking", "text": prose(turn, words: 60)])
                    content.append(["type": "text", "text": markdown(turn)])
                } else {
                    content.append(["type": "text", "text": prose(turn + round, words: 18)])
                }
                for (id, name, input, _, _) in calls {
                    content.append(["type": "tool_use", "id": id, "name": name, "input": input])
                }
                lines.append(
                    message(answer, turn: turn, origin: "assistant", role: "assistant", content))
                for (id, _, _, title, _) in calls {
                    lines.append([
                        "t": "tool", "item": answer, "call": id,
                        "summary": [
                            "ok": true, "title": title, "detail": "60 lines", "tokens": 400,
                            "elapsed_ms": 120,
                        ],
                    ])
                }
                lines.append(
                    message(
                        next(), turn: turn, origin: "tool_results", role: "user",
                        calls.map { result($0.0, $0.4) }))
            }
            lines.append(
                message(
                    next(), turn: turn, origin: "assistant", role: "assistant",
                    [["type": "text", "text": closing(turn)]]))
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
