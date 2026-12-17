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
//   LowApp --self-test          the same against the real `low host --stdio` with a mock
//                               model, in a temporary LOW_HOME
//
// More flags: --fixture NAME|PATH (default chat_basic), --pace-ms N (default 30), and
// --case NAME with --self-test (the cases of ui-spec 10.5; low_view::selftest names them).
//
//   LowApp --screens DIR        draw the design review's captures into DIR and exit
//                               (`Screens.swift`): FakeHost and the screens fixtures, off
//                               screen, nothing of the user's read or written
//   LowApp --hero-frames DIR [--light]
//                               draw the README's animated picture frame by frame into DIR
//                               and exit (`HeroFrames.swift`; `scripts/hero-gif.sh` makes
//                               the GIFs): the launch, then a message sent and answered, on
//                               FakeHost off screen, nothing of the user's read or written

struct LaunchOptions: Sendable {
    var demo = false
    var selfTest = false
    var fixture = "chat_basic"
    var paceMs = 30
    /// `--case`: the screens of ui-spec 10.5 to hold still and count host updates on, by
    /// the names `low_view::selftest::Case` gives them, in that order, each once.
    var selfTestCases: [String] = []
    /// `--screens DIR`: write the captures there instead of opening the app.
    var screens: String?
    /// `--hero-frames DIR`: write the README picture's frames there instead.
    var heroFrames: String?
    /// `--light`: the hero frames on `low-light`.
    var light = false
    var help = false
    var problem: String?

    /// The self-test's cases, in the order they run (`low_view::selftest::Case::ALL`).
    static let selfTestCaseNames = [
        "workspace", "terminal", "models", "settings", "usage", "background", "settle",
        "review", "launch", "attach", "attach_drop", "agents", "agent_sheet", "switch",
        "history",
    ]
    /// The cases that save sessions for the real host to list: `--demo --case all` leaves
    /// them out, and only naming them runs them there.
    static let savingCases = ["switch", "history"]

    static func parse(_ arguments: [String]) -> LaunchOptions {
        var o = LaunchOptions()
        var named: Set<String> = []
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
            case "--case":
                guard let value = args.next(),
                    value == "all" || selfTestCaseNames.contains(value)
                else {
                    let names = (selfTestCaseNames + ["all"]).joined(separator: ", ")
                    o.problem = "--case needs one of \(names)"
                    break
                }
                named.insert(value)
                let wanted = value == "all" ? selfTestCaseNames : [value]
                o.selfTestCases = selfTestCaseNames.filter {
                    o.selfTestCases.contains($0) || wanted.contains($0)
                }
            case "--screens":
                guard let value = args.next(), !value.hasPrefix("-") else {
                    o.problem = "--screens needs a folder"
                    break
                }
                o.screens = value
            case "--hero-frames":
                guard let value = args.next(), !value.hasPrefix("-") else {
                    o.problem = "--hero-frames needs a folder"
                    break
                }
                o.heroFrames = value
            case "--light": o.light = true
            case "-h", "--help": o.help = true
            // Arguments the system adds when it launches an app.
            case _ where arg.hasPrefix("-NS") || arg.hasPrefix("-Apple") || arg.hasPrefix("-psn"):
                _ = arg.hasPrefix("-psn") ? nil : args.next()
            default: o.problem = "unknown argument \(arg)"
            }
        }
        // `switch` and `history` save sessions for the real host to list: `all` on FakeHost
        // leaves them out, and only naming one runs it there.
        if o.demo {
            o.selfTestCases.removeAll { savingCases.contains($0) && !named.contains($0) }
        }
        return o
    }

    static let usage = """
        usage: LowApp [--demo [--fixture NAME|PATH] [--pace-ms N]] [--self-test [--case NAME]]
               LowApp --screens DIR
               LowApp --hero-frames DIR [--light]

          --demo        run on a recorded conversation (tests/fixtures/bridge), without the host
          --self-test   open the window, run a scripted session, print timings and memory as JSON
                        (with --demo on a recorded conversation, otherwise on the real host
                        with a mock model)
          --fixture     the fixture to replay: a name such as chat_basic, or a .jsonl path
          --pace-ms     milliseconds between replayed notifications (default 30)
          --screens     draw the design review's captures of every screen into DIR (DIR/full
                        at full size, DIR scaled to 900 px) and exit
          --hero-frames draw the frames of the README's animated picture into DIR
                        (frame-00000.png and on) and exit; --light on the light theme
          --case        with --self-test: also hold a screen still and count host updates
                        (workspace, terminal, models, settings, usage, background, settle,
                        review, launch, attach, attach_drop, agents, agent_sheet, switch,
                        history, or all; repeatable)
        """
}

/// What `LowApp.init` needs from the command line.
enum Launch {
    @MainActor static var options = LaunchOptions()
}

/// The client the app runs on.
@MainActor func makeClient(_ options: LaunchOptions) -> any LowClient {
    guard options.demo else {
        // `low host --stdio`, found by HostLocator, restarted by its supervisor if it exits.
        var configuration = HostConnection.Configuration()
        if options.selfTest {
            do {
                // A temporary LOW_HOME and a mock model, so no real setting or key is used.
                configuration.arguments += try SelfTest.prepareHost()
            } catch {
                FileHandle.standardError.write(
                    Data("LowApp: cannot prepare the self-test: \(error)\n".utf8))
                exit(2)
            }
        }
        return HostConnection(configuration)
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
if let screens = options.screens {
    // No window of the app's own, no Dock icon, and never the active app: the captures'
    // windows are off screen and cannot take focus.
    NSApplication.shared.setActivationPolicy(.prohibited)
    let dir = URL(fileURLWithPath: screens, isDirectory: true)
    Task { @MainActor in exit(await Screens.run(into: dir)) }
    NSApplication.shared.run()
}
if let frames = options.heroFrames {
    // As `--screens`: never the active app, the frames' window off screen.
    NSApplication.shared.setActivationPolicy(.prohibited)
    let dir = URL(fileURLWithPath: frames, isDirectory: true)
    let light = options.light
    Task { @MainActor in exit(await HeroFrames.run(into: dir, light: light)) }
    NSApplication.shared.run()
}
// The values of our flags (`--case all`) are not documents: AppKit would otherwise ask to
// open a file named `all` and the window would never come up.
UserDefaults.standard.register(defaults: ["NSTreatUnknownArgumentsAsOpen": "NO"])
// A plain executable (not yet in LOW.app) needs this to get a Dock icon and key windows.
NSApplication.shared.setActivationPolicy(.regular)
LowApp.main()
