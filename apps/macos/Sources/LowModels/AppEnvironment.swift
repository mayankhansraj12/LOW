import Foundation
import LowClient
import LowProtocol
import Observation

// Side effects go through `AppEnvironment`, never straight to AppKit or UserDefaults, so
// models stay testable: tests pass the fakes at the bottom of this file and check what was
// called. The app passes live implementations (Sources/LowApp/LiveEnvironment.swift).

/// A notification the app posts: a background session finished, failed or needs the user.
public struct UserNote: Sendable, Hashable {
    public var id: String
    public var title: String
    public var body: String
    /// Clicking it selects this session.
    public var session: SessionID?

    public init(id: String, title: String, body: String, session: SessionID? = nil) {
        self.id = id
        self.title = title
        self.body = body
        self.session = session
    }
}

@MainActor public protocol Notifier: AnyObject, Sendable {
    func post(_ note: UserNote)
    /// The Dock badge; 0 clears it.
    func setBadge(_ count: Int)
}

@MainActor public protocol Clipboard: AnyObject, Sendable {
    func copy(_ text: String)
    func text() -> String?
}

@MainActor public protocol FolderPicker: AnyObject, Sendable {
    /// Ask the user for a folder; `nil` when they cancel.
    func pickFolder(prompt: String) async -> URL?
}

@MainActor public protocol URLOpener: AnyObject, Sendable {
    /// A web page, a mail address or a folder, in the system's handler for it.
    func open(_ url: URL)
    /// Whether a file or folder that is there opens in an application without surprises:
    /// one is registered for its type, and it is not a program, an app or a script that
    /// would run.
    func canOpen(_ url: URL) -> Bool
    /// A file or folder in its default application (a folder in the file manager); when
    /// the open fails, it is shown selected in the file manager instead.
    func openFile(_ url: URL)
    /// The file manager, with the file selected.
    func reveal(_ url: URL)
}

/// Layout state that outlives the app: sidebar width, open sessions, drafts.
@MainActor public protocol Defaults: AnyObject, Sendable {
    func data(forKey key: String) -> Data?
    func set(_ data: Data?, forKey key: String)
}

extension Defaults {
    public func value<T: Decodable>(_ type: T.Type, forKey key: String) -> T? {
        data(forKey: key).flatMap { try? JSONDecoder().decode(type, from: $0) }
    }

    public func setValue<T: Encodable>(_ value: T?, forKey key: String) {
        set(value.flatMap { try? JSONEncoder().encode($0) }, forKey: key)
    }
}

/// The time, for anything that shows or compares it.
public protocol WallClock: Sendable {
    func now() -> Date
}

/// Monotonic time and waiting, for anything that paces itself (the terminal view's resizes).
/// Tests pass a `ManualTicker` and move its time on themselves.
public protocol Ticker: Sendable {
    /// Time since some fixed point; only differences mean anything.
    func now() -> Duration
    /// Wait until `now()` reaches `deadline`, or less when the task is cancelled.
    func sleep(until deadline: Duration) async
}

/// What the host said in `hello`, shared by every model.
@MainActor @Observable public final class HostInfo {
    public private(set) var hello: Hello?
    /// The theme in effect; `/theme` and Settings change it.
    public var theme: Theme
    public var showThinking: Bool
    /// The OS sandbox as last checked: `hello`'s, then each `sandbox` event's.
    public var sandbox: SandboxStatus?

    public init(hello: Hello? = nil) {
        self.hello = hello
        theme = hello?.theme ?? .lowDark
        showThinking = hello?.showThinking ?? false
        sandbox = hello?.sandbox
    }

    public func update(_ hello: Hello) {
        self.hello = hello
        theme = hello.theme
        showThinking = hello.showThinking
        sandbox = hello.sandbox
    }

    /// Commands run inside the OS sandbox: it is on and its check passed. `nil` from a host
    /// that has not said.
    public var sandboxOn: Bool? {
        sandbox.map { $0.enabled && $0.state == .verified }
    }

    public var commands: [CommandInfo] { hello?.commands ?? [] }
    public var keymap: [KeyBinding] { hello?.keymap ?? [] }
    public var lowMemory: Bool { hello?.lowMemory ?? false }
    /// How many cells to attach with.
    public var window: Int { lowMemory ? 100 : 200 }
    /// The most cells a shown session holds by itself, a page at a time while it follows its
    /// end and no turn runs (`[limits] transcript_preload_max`, 0 in low-memory mode); 0
    /// with `preloads` off.
    public var preloadMax: Int {
        guard preloads else { return 0 }
        return lowMemory ? TranscriptLimits.preloadMaxLowMemory : TranscriptLimits.preloadMax
    }
    /// Sessions preload their history. Tests turn it on only where they test it, so the
    /// pages they count are their own.
    public var preloads = true
}

public struct AppEnvironment: Sendable {
    public var notifier: any Notifier
    public var clipboard: any Clipboard
    public var folders: any FolderPicker
    public var urls: any URLOpener
    public var defaults: any Defaults
    public var clock: any WallClock
    public var ticker: any Ticker
    public var info: HostInfo

    public init(
        notifier: any Notifier, clipboard: any Clipboard, folders: any FolderPicker,
        urls: any URLOpener, defaults: any Defaults, clock: any WallClock,
        ticker: any Ticker = SystemTicker(), info: HostInfo
    ) {
        self.notifier = notifier
        self.clipboard = clipboard
        self.folders = folders
        self.urls = urls
        self.defaults = defaults
        self.clock = clock
        self.ticker = ticker
        self.info = info
    }

    /// Fakes for tests and previews.
    @MainActor public static func testing(
        hello: Hello? = nil, folder: URL? = nil, now: Date = Date(timeIntervalSince1970: 0),
        ticker: any Ticker = SystemTicker(), preloads: Bool = false
    ) -> AppEnvironment {
        let info = HostInfo(hello: hello)
        info.preloads = preloads
        return AppEnvironment(
            notifier: RecordingNotifier(), clipboard: MemoryClipboard(),
            folders: FixedFolderPicker(folder), urls: RecordingURLOpener(),
            defaults: MemoryDefaults(), clock: FixedClock(now), ticker: ticker,
            info: info)
    }
}

// MARK: - Fakes

@MainActor public final class RecordingNotifier: Notifier {
    public private(set) var posted: [UserNote] = []
    public private(set) var badge = 0
    public init() {}
    public func post(_ note: UserNote) { posted.append(note) }
    public func setBadge(_ count: Int) { badge = count }
}

@MainActor public final class MemoryClipboard: Clipboard {
    public var contents: String?
    public init(_ contents: String? = nil) { self.contents = contents }
    public func copy(_ text: String) { contents = text }
    public func text() -> String? { contents }
}

@MainActor public final class FixedFolderPicker: FolderPicker {
    public var folder: URL?
    public private(set) var asked = 0
    public init(_ folder: URL? = nil) { self.folder = folder }
    public func pickFolder(prompt: String) async -> URL? {
        asked += 1
        return folder
    }
}

@MainActor public final class RecordingURLOpener: URLOpener {
    /// What `open` and `openFile` were given.
    public private(set) var opened: [URL] = []
    /// What `reveal` was given.
    public private(set) var revealed: [URL] = []
    /// File extensions no application is registered for.
    public var unknownTypes: Set<String> = []
    public init() {}
    public func open(_ url: URL) { opened.append(url) }
    public func canOpen(_ url: URL) -> Bool { !unknownTypes.contains(url.pathExtension) }
    public func openFile(_ url: URL) { opened.append(url) }
    public func reveal(_ url: URL) { revealed.append(url) }
}

@MainActor public final class MemoryDefaults: Defaults {
    public private(set) var store: [String: Data] = [:]
    public init() {}
    public func data(forKey key: String) -> Data? { store[key] }
    public func set(_ data: Data?, forKey key: String) { store[key] = data }
}

public struct SystemClock: WallClock {
    public init() {}
    public func now() -> Date { Date() }
}

public struct FixedClock: WallClock {
    public var date: Date
    public init(_ date: Date) { self.date = date }
    public func now() -> Date { date }
}

/// The system's monotonic clock.
public struct SystemTicker: Ticker {
    private let origin = ContinuousClock.now
    public init() {}
    public func now() -> Duration { ContinuousClock.now - origin }
    public func sleep(until deadline: Duration) async {
        let wait = deadline - now()
        if wait > .zero { try? await Task.sleep(for: wait) }
    }
}

/// A clock that stands still until `advance(by:)`: sleepers whose time has come wake then,
/// in order. A cancelled sleeper wakes at once.
public final class ManualTicker: Ticker, @unchecked Sendable {
    private struct Sleeper {
        var id: Int
        var deadline: Duration
        var wake: CheckedContinuation<Void, Never>
    }

    private let lock = NSLock()
    private var time: Duration = .zero
    private var sleepers: [Sleeper] = []
    private var nextID = 0

    public init() {}

    public func now() -> Duration { lock.withLock { time } }

    /// How many are asleep.
    public var sleeping: Int { lock.withLock { sleepers.count } }

    public func sleep(until deadline: Duration) async {
        let id = lock.withLock {
            nextID += 1
            return nextID
        }
        await withTaskCancellationHandler {
            await withCheckedContinuation { (wake: CheckedContinuation<Void, Never>) in
                let now: Bool = lock.withLock {
                    if deadline <= time || Task.isCancelled { return true }
                    sleepers.append(Sleeper(id: id, deadline: deadline, wake: wake))
                    return false
                }
                if now { wake.resume() }
            }
        } onCancel: {
            wakeUp { $0.id == id }
        }
    }

    /// Move time on and wake everyone whose time has come.
    public func advance(by duration: Duration) {
        let now = lock.withLock {
            time += duration
            return time
        }
        wakeUp { $0.deadline <= now }
    }

    private func wakeUp(_ due: (Sleeper) -> Bool) {
        let woken: [Sleeper] = lock.withLock {
            let woken = sleepers.filter(due).sorted { $0.deadline < $1.deadline }
            sleepers.removeAll(where: due)
            return woken
        }
        for sleeper in woken { sleeper.wake.resume() }
    }
}
