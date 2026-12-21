import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// The model manager and the sidebar foot (package M8; ui-spec 12.4, E8/M8).
@MainActor
@Suite("The model manager and the sidebar foot")
struct ModelsViewTests {
    /// The download conversation played by a `FakeHost`, the manager loaded from it.
    private func manager() async throws -> (FakeHost, ModelsModel) {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("jobs_pull"), on: host)
        let env = AppEnvironment.testing()
        env.info.update(
            try await host.hello(client: ClientInfo(name: "LOW.app", version: "0.1.0")))
        let models = ModelsModel(client: host, env: env)
        host.start { events in
            for event in events { models.apply(event) }
        }
        try await models.load()
        return (host, models)
    }

    /// The outline of a view, one element per line.
    private func outline(_ models: ModelsModel, _ tab: ModelsModel.Tab) -> [String] {
        models.tab = tab
        return ModelsOutline.page(models).map(\.description)
    }

    private func head(_ selected: String) -> [String] {
        let radios = ["Library", "Discover", "Activity"].map { label in
            label == selected ? "radio | \(label) | checked" : "radio | \(label)"
        }
        return ["heading | Local models", "radio group | Local models view | \(selected)"] + radios
    }

    private let machine = [
        "group | This computer | 8 GB memory · Apple M2 · 4.3 GB usable for models",
        "image | Memory | Nothing running. 4.3 gigabytes free",
        "button | Check again",
    ]
    private let machineRunning = [
        "group | This computer | 8 GB memory · Apple M2 · 4.3 GB usable for models",
        "image | Memory | 2.9 of 4.3 gigabytes. granite-4.2-3b 2.9",
        "button | Check again",
    ]
    private let discoverHead = [
        "text field | Search the catalog", "toggle button | Fits this Mac",
        "toggle button | Small", "toggle button | Coding", "toggle button | Vision",
        "button | Add from Hugging Face…",
    ]
    private let files = "text | Files are kept in /Users/demo/.local/share/low/models."
    private let failed = [
        "row | qwen3.5-4b | No model repo `ggml-org/Qwen3.5-4B-GGUF` with revision `main`.",
        "button | Retry",
        "button | Remove",
    ]
    private let paused = [
        "row | ibm-granite/granite-4.2-8b-GGUF:Q4_K_M | 2 %, Paused at 105 MB of 4.9 GB",
        "progress indicator | Downloading ibm-granite/granite-4.2-8b-GGUF:Q4_K_M | 2 percent",
        "button | Resume",
        "button | Cancel",
    ]
    private let running =
        "group | granite-4.2-3b | Running, granite-4.2-3b-Q4_K_M.gguf · 2.0 GB on disk · port 41231 · 32K context"

    @Test("a card's chips say Loading or Could not load; its detail panel lists the server log")
    func chipsAndLog() async throws {
        let (host, models) = try await manager()
        await models.download("granite-4.2-3b")
        await host.settle()
        await models.jobs.settle()
        var card = try #require(models.installedCards.first)
        card.state = .loading
        #expect(ModelsOutline.cardChips(card) == ["Loading"])
        card.state = .failed("out of memory")
        #expect(ModelsOutline.cardChips(card) == ["Could not load"])

        host.reply(RPC.ServerLog.self, with: ServerLog(lines: ["main: server is listening"]))
        models.openDetail("granite-4.2-3b")
        await models.loadLogs()
        let panel = outline(models, .library).drop { $0 != "group | Details of granite-4.2-3b" }
        #expect(
            Array(panel) == [
                "group | Details of granite-4.2-3b", "button | Close details",
                "image | Memory | 2.9 of 4.3 gigabytes. Weights 1.9, KV cache 0.6, compute 0.4, free 1.5",
                "text | Fits",
                "radio group | Context size | 32K", "radio | 4K", "radio | 8K", "radio | 16K",
                "radio | 32K | checked", "radio | 64K", "radio | 128K",
                "radio group | KV cache | f16", "radio | f16 | checked", "radio | q8_0",
                "radio | q4_0",
                "group | Server log", "button | Open the log file", "button | Benchmark",
            ])
        #expect(renders(ModelDetailPanel(model: models, card: card, sessions: DetailSessions())))
        models.closeDetail()
        #expect(!outline(models, .library).contains("group | Details of granite-4.2-3b"))
    }

    @Test("the overview fixture yields the expected outline of the three views")
    func outlines() async throws {
        let (host, models) = try await manager()

        // First run: nothing installed, two downloads kept from before.
        #expect(
            outline(models, .library)
                == head("Library") + machine + [
                    "group | No local models yet | Pick one from the catalog. LOW chooses the file that fits this computer.",
                    "button | Browse the catalog", "button | Add a .gguf file…",
                    files,
                ])
        #expect(
            outline(models, .discover)
                == head("Discover") + machine + discoverHead + [
                    "row | InternVL3 2B Instruct | Fits · 32K context, 2B, reads images, Apache-2.0, from 1.1 GB",
                    "button | Download",
                    "row | IBM Granite 4.2 3B | Fits · 32K context, dense 3B, thinking on request, Apache-2.0, from 1.5 GB",
                    "button | Download",
                    "row | PrismML Ternary Bonsai 2 9B | Fits · 32K context, 9B with ternary weights, hybrid attention, Apache-2.0, from 2.0 GB",
                    "button | Download",
                    "row | Qwen3-VL 4B Instruct | Fits · 32K context, dense 4B, reads images, Apache-2.0, from 2.5 GB",
                    "button | Download",
                    "row | Qwen3.5 4B | Tight · 32K context, 4B, hybrid attention, Apache-2.0, from 3.0 GB",
                    "button | Download",
                    "text | 11 larger models are hidden: they need more memory than this computer has.",
                    "button | Show",
                    files,
                ])
        #expect(outline(models, .activity) == head("Activity") + machine + failed + paused)

        let memory =
            "image | Memory | 2.9 of 4.3 gigabytes. Weights 1.9, KV cache 0.6, compute 0.4, free 1.5"
        // The smallest model downloaded: it is installed and its server runs.
        await models.download("granite-4.2-3b")
        await host.settle()
        await models.jobs.settle()
        #expect(
            outline(models, .library)
                == head("Library") + machineRunning + [
                    running, "button | Stop", "button with menu | More actions", memory,
                    "button | Add a model",
                    files,
                ])
        let discoverRows = head("Discover").count + machine.count + discoverHead.count
        #expect(
            outline(models, .discover).prefix(discoverRows + 4)
                == ArraySlice(
                    head("Discover") + machineRunning + discoverHead + [
                        "row | InternVL3 2B Instruct | Fits · 32K context, 2B, reads images, Apache-2.0, from 1.1 GB",
                        "button | Download",
                        "row | IBM Granite 4.2 3B | Fits · 32K context, dense 3B, thinking on request, Apache-2.0, from 1.5 GB, Running",
                        "row | PrismML Ternary Bonsai 2 9B | Fits · 32K context, 9B with ternary weights, hybrid attention, Apache-2.0, from 2.0 GB",
                    ]))
        let finished =
            "row | granite-4.2-3b-Q4_K_M.gguf | Finished · 2.0 GB · added as local/granite-4.2-3b"
        #expect(
            outline(models, .activity)
                == head("Activity") + machineRunning + failed + paused + [
                    finished, "button | Clear finished",
                ])

        // With a way to start a session, a finished download offers one.
        models.tab = .activity
        let withSession = ModelsOutline.page(models, canStartSession: true).map(\.description)
        #expect(withSession.contains("button | Start a session"))
    }

    @Test("the load sequence's words and stage bar are load-format.json's")
    func loadFormat() throws {
        let url = Fixture.directory.deletingLastPathComponent()
            .appendingPathComponent("ui/load-format.json")
        let root = try Wire.decode(JSONValue.self, from: Data(contentsOf: url))
        guard case .array(let lines)? = root["lines"], case .array(let bars)? = root["segments"],
            case .array(let stages)? = root["stages"]
        else {
            Issue.record("load-format.json has no lines, segments or stages")
            return
        }
        #expect(lines.count >= 6 && bars.count >= 6 && stages.count == 5)
        for line in lines {
            let stage = line["stage"]?.stringValue.flatMap(LoadStage.init(rawValue:))
            guard case .number(let elapsed)? = line["elapsed_s"] else {
                Issue.record("no elapsed_s")
                continue
            }
            let text = LoadSequence.line(
                model: try #require(line["model"]?.stringValue), stage: stage,
                etaMs: line["eta_ms"]?.intValue, elapsed: elapsed)
            #expect(text == line["text"]?.stringValue, "\(line["case"]?.stringValue ?? "")")
        }
        for entry in stages {
            let stage = try #require(entry["stage"]?.stringValue.flatMap(LoadStage.init(rawValue:)))
            #expect(LoadSequence.stageWords(stage) == entry["words"]?.stringValue)
        }
        for bar in bars {
            let name = bar["case"]?.stringValue ?? ""
            let stage = bar["stage"]?.stringValue.flatMap(LoadStage.init(rawValue:))
            let progress: Double? = if case .number(let p)? = bar["progress"] { p } else { nil }
            let fills = LoadSequence.segments(stage: stage, progress: progress)
            guard case .array(let want)? = bar["bar"], want.count == fills.count else {
                Issue.record("\(name): four segments")
                continue
            }
            for (i, pair) in want.enumerated() {
                guard case .array(let cell) = pair, cell.count == 2 else { continue }
                #expect(cell[0].stringValue == LoadSegment.allCases[i].label, "\(name)")
                switch (cell[1], fills[i]) {
                case (.string("passed"), .passed), (.string("ahead"), .ahead),
                    (.string("live"), .live(nil)):
                    break
                case (.number(let share), .live(let got?)):
                    #expect(abs(share - got) < 1e-6, "\(name) \(i)")
                default:
                    Issue.record("\(name) segment \(i): \(cell[1]) is drawn \(fills[i])")
                }
            }
        }
        // The value for assistive technology (8.3).
        #expect(
            LoadSequence.descriptor(model: "bonsai", stage: .read, etaMs: 9000, elapsed: 4)
                .description
                == "progress indicator | Loading bonsai | reading the model, about 9 seconds left")
        #expect(
            LoadSequence.descriptor(model: "bonsai", stage: nil, etaMs: nil, elapsed: 0.4)
                .value == "starting the server, 1 second")
        #expect(
            renders(
                LoadSequence(model: "bonsai-2.5-27b", stage: .weights, progress: 0.4, etaMs: 9000)
                    .frame(width: 280)))
        #expect(renders(LoadSequence(model: "bonsai-2.5-27b", stage: .read).frame(width: 280)))
    }

    @Test("a loading model's card shows the stage, the time left and the plan's bar")
    func loadingCard() async throws {
        let parts = ModelsModel.MemoryParts(
            weightsMib: 5530, kvCacheMib: 2150, computeMib: 410, budgetMib: 10_854)
        var card = ModelsModel.Card(
            id: "bonsai-2.5-27b", model: "local/bonsai-2.5-27b", state: .loading,
            isDefault: false, fit: .fits, file: "Ternary-Bonsai-2.5-27B-Q2_0.gguf", path: nil,
            facts: "7.7 GB on disk", server: nil, actions: [.cancel], memory: parts)
        card.menu = [.details]
        card.load = LoadProgress(stage: .weights, progress: 0.6, etaMs: 9000)
        #expect(
            ModelsOutline.cardTree(card).map(\.description) == [
                "group | bonsai-2.5-27b | Loading, Ternary-Bonsai-2.5-27B-Q2_0.gguf · 7.7 GB on disk",
                "  progress indicator | Loading bonsai-2.5-27b | loading the weights, about 9 seconds left",
                "  button | Cancel",
                "  button with menu | More actions",
                "  image | Memory | 7.9 of 10.6 gigabytes. Weights 5.4, KV cache 2.1, compute 0.4, free 2.7",
            ])
        let loading = try #require(
            renderedSize(ModelCard(card: card, isBusy: false) { _ in }.frame(width: 280), Look()))
        card.load = nil
        card.state = .running
        let ready = try #require(
            renderedSize(ModelCard(card: card, isBusy: false) { _ in }.frame(width: 280), Look()))
        #expect(loading.height != ready.height)
    }

    @Test("fit-bar segment widths equal round(part / budget * width)")
    func segmentWidths() throws {
        let parts = ModelsModel.MemoryParts(
            weightsMib: 5530, kvCacheMib: 2150, computeMib: 410, budgetMib: 10_854)
        let plan = MemoryPlan(parts)
        #expect(
            plan == MemoryPlan(weightsMb: 5530, kvCacheMb: 2150, computeMb: 410, budgetMb: 10_854))
        for width in [100.0, 420, 640, 832] {
            let want = [5530.0, 2150, 410].map { CGFloat(($0 / 10_854 * width).rounded()) }
            #expect(FitBar.segmentWidths(plan, width: CGFloat(width)) == want, "\(width)")
        }
        // A card with the plan's parts draws the bar, and names it.
        let card = ModelsModel.Card(
            id: "bonsai-2.5-27b", model: "local/bonsai-2.5-27b", state: .running,
            isDefault: true, fit: .fits, file: "Ternary-Bonsai-2.5-27B-Q2_0.gguf", path: nil,
            facts: "7.7 GB on disk · port 51234 · 64K context", server: nil, actions: [.stop],
            memory: parts)
        #expect(
            ModelsOutline.card(card).map(\.description) == [
                "group | bonsai-2.5-27b | Running, Ternary-Bonsai-2.5-27B-Q2_0.gguf · 7.7 GB on disk · port 51234 · 64K context · default",
                "button | Stop",
                "image | Memory | 7.9 of 10.6 gigabytes. Weights 5.4, KV cache 2.1, compute 0.4, free 2.7",
            ])
        var stopped = card
        stopped.state = .stopped
        stopped.memory = nil
        let bare = try #require(
            renderedSize(ModelCard(card: stopped, isBusy: false) { _ in }.frame(width: 832), Look())
        )
        let full = try #require(
            renderedSize(ModelCard(card: card, isBusy: false) { _ in }.frame(width: 832), Look()))
        stopped.memory = parts
        let thin = try #require(
            renderedSize(ModelCard(card: stopped, isBusy: false) { _ in }.frame(width: 832), Look())
        )
        #expect(full.height > thin.height && thin.height > bare.height)
    }

    @Test("verdicts map to the three chips, and unknown to a quiet one")
    func verdicts() async throws {
        let cases: [(Fit, FitVerdict, String, ChipVariant, ChipMark?)] = [
            (.fits, .fits, "Fits", .ok, .glyph(.check)),
            (.tight, .tight, "Tight", .warn, .icon(.alert)),
            (.noFit, .tooBig, "Too big", .err, .glyph(.cross)),
            (.unknown, .unknown, "Unknown", .quiet, nil),
        ]
        for (fit, verdict, word, variant, mark) in cases {
            #expect(FitVerdict(fit) == verdict)
            #expect(verdict.word == word && verdict.variant == variant && verdict.mark == mark)
        }
        #expect([A11y.fits, A11y.tight, A11y.tooBig] == ["Fits", "Tight", "Too big"])
        let (_, models) = try await manager()
        let words = models.overview?.catalog.map { FitVerdict($0.fit).word } ?? []
        #expect(words.filter { $0 == "Fits" }.count == 4)
        #expect(words.filter { $0 == "Tight" }.count == 1)
        #expect(words.filter { $0 == "Too big" }.count == 11)
    }

    @Test("the sidebar foot follows jobs and servers")
    func foot() async throws {
        // The fixture's replies, its job events applied one at a time.
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("jobs_pull"), on: host)
        let jobs = JobsModel(client: host, env: .testing())
        await jobs.loadIfNeeded()
        let nav = ["button | Local models", "button | Usage", "button | Settings"]
        func lines(_ route: Route? = .workspace) -> [String] {
            ModelsOutline.foot(jobs.foot, route: route).map(\.description)
        }
        #expect(lines() == nav)

        // A download under way shows a row; done, the server it started shows instead.
        let events = try Fixture.named("jobs_pull").events()
        for event in events.prefix(3) { jobs.apply(event) }
        #expect(lines() == ["button | Downloads | 1 download, 26 percent"] + nav)
        #expect(
            jobs.foot.transfers.map { ModelsOutline.footDownload($0.downloads[0]).description }
                == "button | granite-4.2-3b | 26 %, 1.4 min")
        jobs.apply(events[4])
        await jobs.settle()
        // The foot asks for no overview: the server's state comes from the models to choose.
        #expect(lines() == nav)
        host.reply(
            RPC.ModelsList.self,
            with: ModelChoiceList(models: [
                ModelChoice(
                    id: "local/granite-4.2-3b", name: "granite-4.2-3b", provider: "local",
                    group: "Local models", source: .local,
                    state: .ready(port: 41231, ctx: 32768, owned: true))
            ]))
        await jobs.modelChoices.load()
        #expect(
            lines() == [
                "button | Local model granite-4.2-3b | Ready", "button | Stop model",
            ] + nav)
        #expect(renders(SidebarFooter(model: jobs).frame(width: 264)))

        // In the app, the rows open the model manager on their view, and "Local models" is
        // selected while it is open.
        let app = AppModel(client: FakeHost(), env: .testing())
        #expect(app.route == .workspace)
        SidebarFooter.open(.library, in: app)
        #expect(app.route == .models && app.models.tab == .library)
        app.route = .workspace
        SidebarFooter.open(nil, in: app)
        #expect(app.route == .models && app.models.tab == .library)
        SidebarFooter.open(.activity, in: app)
        #expect(app.models.tab == .activity)
        #expect(
            lines(app.route).suffix(3) == [
                "button | Local models | selected", "button | Usage", "button | Settings",
            ])
        #expect(renders(SidebarFooter(model: app).frame(width: 264)))
    }

    @Test("every view and every download state renders, in every palette")
    func renders() async throws {
        let (host, models) = try await manager()
        await models.download("granite-4.2-3b")
        await host.settle()
        await models.jobs.settle()
        for name in Palette.builtinNames {
            let look = try #require(Look(theme: name))
            for tab in ModelsModel.Tab.allCases {
                models.tab = tab
                let column = ModelsColumn(model: models, onStartSession: { _ in })
                    .frame(width: Tokens.Layout.pageColumn)
                    .background(look.color(.background))
                    .look(look)
                let renderer = ImageRenderer(content: column)
                renderer.scale = 1
                let image = try #require(renderer.cgImage, "\(name) \(tab)")
                #expect(image.height > 100, "\(name) \(tab)")
                #expect(colors(NSBitmapImageRep(cgImage: image)) > 3, "\(name) \(tab)")
            }
        }
        // Each state of 6.5 has its row.
        let states = Set(models.downloads.map(\.state))
        #expect(states == [.failed, .paused, .finished])
        for download in models.downloads {
            #expect(
                renders(
                    DownloadRow(download: download, isBusy: false, canStartSession: true) { _ in }))
        }
        #expect(renders(ModelsHead(model: models)))
        _ = hosted(ModelsView(model: models))
        models.showTooBig = true
        #expect(renders(CatalogView(model: models)))
    }

    @Test("given the shell's sidebar state, the head starts with the sidebar toggle")
    func sidebarToggle() async throws {
        let (_, models) = try await manager()
        let toggle = "toggle button | Sidebar | pressed"
        #expect(outline(models, .library).first == "heading | Local models")
        #expect(
            ModelsOutline.page(models, sidebar: true).map(\.description).prefix(2)
                == [toggle, "heading | Local models"])
        #expect(
            ModelsOutline.head(models, sidebar: false).first?.description
                == "toggle button | Sidebar")
        var open = true
        let binding = Binding(get: { open }, set: { open = $0 })
        #expect(renders(ModelsHead(model: models, sidebar: binding)))
        _ = hosted(ModelsView(model: models, sidebar: binding))
    }

    @Test("the page lays out in a window while loading and after a failure")
    func loadingAndFailure() async {
        let host = FakeHost()
        let models = ModelsModel(client: host, env: .testing())
        #expect(ModelsOutline.page(models).map(\.description) == head("Library"))
        await models.loadIfNeeded()
        let lines = ModelsOutline.page(models).map(\.description)
        #expect(
            lines.prefix(8)
                == ArraySlice(
                    head("Library") + [
                        "alert | FakeHost has no reply for `jobs.list`", "button | Close",
                    ]))
        _ = hosted(ModelsView(model: models))
    }

    private func renders(_ view: some View) -> Bool {
        let renderer = ImageRenderer(content: view.look(Look()))
        renderer.scale = 1
        return renderer.cgImage.map { $0.width > 0 && $0.height > 0 } ?? false
    }

    private func hosted(_ view: some View) -> NSView {
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1100, height: 720), styleMask: [.titled],
            backing: .buffered, defer: true)
        let host = NSHostingView(rootView: view.look(Look()))
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        return host
    }

    /// Distinct colours on a grid of samples, up to 64.
    private func colors(_ rep: NSBitmapImageRep) -> Int {
        var seen = Set<[Int]>()
        for x in stride(from: 0, to: rep.pixelsWide, by: 5) {
            for y in stride(from: 0, to: rep.pixelsHigh, by: 5) {
                var samples = [Int](repeating: 0, count: max(4, rep.samplesPerPixel))
                rep.getPixel(&samples, atX: x, y: y)
                seen.insert(Array(samples.prefix(3)))
                if seen.count > 64 { return seen.count }
            }
        }
        return seen.count
    }
}
