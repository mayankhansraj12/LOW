import AppKit
import Foundation
import LowClient
import LowModels
import LowProtocol

// LOW for macOS.
//
//   LowApp                      the app, talking to the bundled `low host --stdio`
//   LowApp --demo               the app on FakeHost and a fixture: no Rust, no model
//   LowApp --demo --self-test   open the window, replay the fixture, measure, print one
//                               line of JSON and exit (0 when the numbers are good)
//
// More flags: --fixture NAME|PATH (default chat_basic), --pace-ms N (default 30).

struct LaunchOptions: Sendable {
    var demo = false
    var selfTest = false
    var fixture = "chat_basic"
    var paceMs = 30
    var help = false
    var problem: String?

    static func parse(_ arguments: [String]) -> LaunchOptions {
        var o = LaunchOptions()
        var args = arguments.dropFirst().makeIterator()
        while let arg = args.next() {
            switch arg {
            case "--demo": o.demo = true
            case "--self-test": o.selfTest = true
            case "--fixture":
                guard let value = args.next() else {
                    o.problem = "--fixture needs a name or a path"
                    break
                }
                o.fixture = value
            case "--pace-ms":
                guard let value = args.next().flatMap({ Int($0) }), value >= 0 else {
                    o.problem = "--pace-ms needs a number of milliseconds"
                    break
                }
                o.paceMs = value
            case "-h", "--help": o.help = true
            // Arguments the system adds when it launches an app.
            case _ where arg.hasPrefix("-NS") || arg.hasPrefix("-Apple") || arg.hasPrefix("-psn"):
                _ = arg.hasPrefix("-psn") ? nil : args.next()
            default: o.problem = "unknown argument \(arg)"
            }
        }
        if o.selfTest && !o.demo {
            o.problem = "--self-test needs --demo until the host connection is built"
        }
        return o
    }

    static let usage = """
        usage: LowApp [--demo [--fixture NAME|PATH] [--pace-ms N]] [--self-test]

          --demo        run on a recorded conversation (tests/fixtures/bridge), without the host
          --self-test   with --demo: open the window, replay, print timings and memory as JSON
          --fixture     the fixture to replay: a name such as chat_basic, or a .jsonl path
          --pace-ms     milliseconds between replayed notifications (default 30)
        """
}

/// What `LowApp.init` needs from the command line.
enum Launch {
    @MainActor static var options = LaunchOptions()
}

/// The client the app runs on.
@MainActor func makeClient(_ options: LaunchOptions) -> any LowClient {
    guard options.demo else {
        // Package S1 replaces this with the supervised `low host --stdio` connection.
        return UnavailableHost(
            reason: "the host connection is not built yet; start LOW with --demo")
    }
    do {
        let fixture: Fixture
        if options.fixture.hasSuffix(".jsonl") {
            fixture = try Fixture(contentsOf: URL(fileURLWithPath: options.fixture))
        } else {
            fixture = try Fixture.named(options.fixture)
        }
        let host = FakeHost()
        FixturePlayer.install(fixture, on: host, pace: .milliseconds(options.paceMs))
        return host
    } catch {
        FileHandle.standardError.write(Data("LowApp: cannot load the fixture: \(error)\n".utf8))
        exit(2)
    }
}

/// A client for when there is no host: every call fails, and the app shows why.
final class UnavailableHost: LowClient {
    let reason: String

    init(reason: String) {
        self.reason = reason
    }

    func call<P: Encodable & Sendable, R: Decodable & Sendable>(
        _ method: String, _ params: P, as: R.Type, timeout: Duration
    ) async throws -> R {
        throw LowError.disconnected(reason)
    }

    func start(deliver: @escaping @MainActor @Sendable ([HostEvent]) -> Void) {
        let reason = reason
        DispatchQueue.main.async {
            MainActor.assumeIsolated { deliver([.disconnected(reason: reason, stderrTail: [])]) }
        }
    }
}

let options = LaunchOptions.parse(CommandLine.arguments)
if options.help {
    print(LaunchOptions.usage)
    exit(0)
}
if let problem = options.problem {
    FileHandle.standardError.write(Data("LowApp: \(problem)\n\n\(LaunchOptions.usage)\n".utf8))
    exit(2)
}
Launch.options = options
// A plain executable (not yet in LOW.app) needs this to get a Dock icon and key windows.
NSApplication.shared.setActivationPolicy(.regular)
LowApp.main()
