// swift-format-ignore-file
//
// Generated from docs/design/tokens.toml by
//     cargo run -p low-view --example design_tokens -- write
// Do not edit by hand. A Rust test fails when this file differs from the generator.

import CoreGraphics

/// The design tokens of ui-spec.md section 3: lengths in points, durations in
/// milliseconds, rates per second.
public enum Tokens {
    /// The format version of the token file.
    public static let version = 1

    /// `[space]`: the only gaps and paddings allowed.
    public enum Space {
        public static let sp0: CGFloat = 0
        public static let sp2: CGFloat = 2
        public static let sp4: CGFloat = 4
        public static let sp6: CGFloat = 6
        public static let sp8: CGFloat = 8
        public static let sp12: CGFloat = 12
        public static let sp16: CGFloat = 16
        public static let sp20: CGFloat = 20
        public static let sp24: CGFloat = 24
        public static let sp32: CGFloat = 32
        public static let sp40: CGFloat = 40
        public static let sp48: CGFloat = 48
        public static let sp64: CGFloat = 64
    }

    /// `[radius]`.
    public enum Radius {
        public static let xs: CGFloat = 4
        public static let sm: CGFloat = 6
        public static let md: CGFloat = 8
        public static let lg: CGFloat = 12
        public static let xl: CGFloat = 14
        public static let pill: CGFloat = 999
    }

    /// `[stroke]`: line widths.
    public enum Stroke {
        public static let hairline: CGFloat = 1
        public static let focus: CGFloat = 2
        public static let focusOffset: CGFloat = 1
        public static let icon: CGFloat = 1.5
        public static let caret: CGFloat = 2
    }

    /// `[size]`: heights and paddings by density, and sizes that never change.
    public enum Size {
        public static let comfortable = SizeSet(control: 28, controlLg: 32, input: 32, row: 28, sessionRow: 48, projectRow: 28, header: 44, tabBar: 36, statusLine: 28, toolRow: 28, paletteRow: 36, bodyLine: 22, blockGap: 12, turnGap: 32, stepGap: 2, composerPad: 12, cardPad: 12, reviewSummary: 40, reviewIndexRow: 28, reviewFile: 32, reviewHunk: 24, reviewSend: 44, settingsRow: 40, fileTile: 48, fileWell: 40, fileCard: 56, agentRow: 44)
        public static let compact = SizeSet(control: 24, controlLg: 28, input: 28, row: 24, sessionRow: 28, projectRow: 24, header: 36, tabBar: 30, statusLine: 24, toolRow: 24, paletteRow: 30, bodyLine: 20, blockGap: 8, turnGap: 20, stepGap: 2, composerPad: 8, cardPad: 8, reviewSummary: 34, reviewIndexRow: 24, reviewFile: 28, reviewHunk: 22, reviewSend: 38, settingsRow: 32, fileTile: 40, fileWell: 32, fileCard: 48, agentRow: 28)
        public static let fixed = Tokens.FixedSizes(icon: 16, iconSm: 14, iconLg: 20, hitMin: 24, chip: 20, badge: 16, statusGlyph: 12, scrollbar: 8, resizeGrip: 6, progress: 4, meterBarW: 56, meterBarH: 6, fitBar: 8, loadStage: 4, loadStageGap: 2, loadLabelGap: 4, statTile: 72, stackedBar: 8, fileTileMin: 160, fileTileMax: 240, fileCardW: 280, galleryTile: 120, galleryOneW: 320, galleryOneH: 240, galleryMin: 96)

        /// The size table of a density.
        public static func set(_ density: Density) -> SizeSet {
            density == .compact ? compact : comfortable
        }
    }

    /// `[layout]`: pane widths, columns, surfaces and the widths where layouts change.
    public enum Layout {
        public static let windowDefault: CGSize = CGSize(width: 1280, height: 800)
        public static let windowMinEgui: CGSize = CGSize(width: 480, height: 360)
        public static let windowMinMacos: CGSize = CGSize(width: 640, height: 400)
        public static let headerMacos: CGFloat = 52
        public static let sidebarDefault: CGFloat = 264
        public static let sidebarMin: CGFloat = 216
        public static let sidebarMax: CGFloat = 420
        public static let inspectorDefault: CGFloat = 360
        public static let inspectorMin: CGFloat = 300
        public static let inspectorMax: CGFloat = 640
        public static let chatMin: CGFloat = 400
        public static let column: CGFloat = 760
        public static let columnWide: CGFloat = 960
        public static let columnPad: CGFloat = 24
        public static let columnPadMin: CGFloat = 16
        public static let bubbleMaxFrac: CGFloat = 0.85
        public static let composerMaxLines: Int = 10
        public static let composerMaxFrac: CGFloat = 0.4
        public static let breakpointWide: CGFloat = 1180
        public static let breakpointNarrow: CGFloat = 760
        public static let breakpointCompact: CGFloat = 640
        public static let settingsNav: CGFloat = 220
        public static let settingsColumn: CGFloat = 680
        public static let pageColumn: CGFloat = 880
        public static let onboardingColumn: CGFloat = 640
        public static let paletteW: CGFloat = 600
        public static let paletteTop: CGFloat = 96
        public static let paletteMaxH: CGFloat = 440
        public static let dialogW: CGFloat = 440
        public static let popoverW: CGFloat = 320
        public static let toastW: CGFloat = 360
        public static let toastMax: Int = 3
        public static let menuMinW: CGFloat = 180
        public static let menuMaxW: CGFloat = 320
        public static let tooltipMaxW: CGFloat = 280
        public static let completionMaxW: CGFloat = 480
        public static let completionRows: Int = 8
        public static let popoverMaxW: CGFloat = 480
        public static let switcherW: CGFloat = 420
        public static let newSessionW: CGFloat = 520
        public static let drawerMargin: CGFloat = 56
        public static let settingsWindowMacos: CGSize = CGSize(width: 780, height: 560)
        public static let themeCard: CGSize = CGSize(width: 148, height: 92)
        public static let columnPadNarrowBelow: CGFloat = 560
        public static let inspectorIconTabsBelow: CGFloat = 340
        public static let diffOneNumberBelow: CGFloat = 560
        public static let reviewKeepAllFrom: CGFloat = 420
        public static let reviewFileActionsFrom: CGFloat = 480
        public static let reviewTrimBelow: CGFloat = 480
        public static let reviewRail: CGFloat = 240
        public static let reviewRailMin: CGFloat = 200
        public static let reviewRailMax: CGFloat = 320
        public static let reviewRailFrom: CGFloat = 720
        public static let reviewSplitFrom: CGFloat = 880
        public static let reviewTrackW: CGFloat = 96
        public static let reviewTrackWWide: CGFloat = 144
        public static let gripSnap: CGFloat = 8
        public static let approvalWrapBelow: CGFloat = 520
        public static let onboardingStackBelow: CGFloat = 720
        public static let modelCardMin: CGFloat = 280
        public static let modelDetailW: CGFloat = 420
        public static let pickerW: CGFloat = 320
        public static let suggestedWrapBelow: CGFloat = 560
        public static let agentsIndent: CGFloat = 20
        public static let agentSheetW: CGFloat = 840
        public static let agentSheetH: CGFloat = 820
    }

    /// `[limits]`: how much of long content is shown before the user asks for more.
    public enum Limits {
        public static let transcriptWindow: Int = 200
        public static let transcriptPage: Int = 200
        public static let transcriptPageMax: Int = 500
        public static let transcriptRunway: Int = 150
        public static let transcriptPreloadMax: Int = 10000
        public static let layoutCacheRows: Int = 256
        public static let keptSessions: Int = 5
        public static let userMessageLines: Int = 12
        public static let userMessageHead: Int = 10
        public static let codeBlockLines: Int = 40
        public static let codeBlockHead: Int = 24
        public static let highlightMaxLines: Int = 400
        public static let toolOutputLines: Int = 12
        public static let toolLiveLines: Int = 6
        public static let toolFailedLines: Int = 12
        public static let toolOutputBytes: Int = 65536
        public static let diffLines: Int = 400
        public static let diffHead: Int = 200
        public static let diffMaxBytes: Int = 1048576
        public static let approvalDiffLines: Int = 18
        public static let approvalTextLines: Int = 12
        public static let reasoningLiveLines: Int = 8
        public static let sessionsPerProject: Int = 5
        public static let sessionsMore: Int = 10
        public static let followThreshold: CGFloat = 24
        public static let pillDistance: CGFloat = 240
        public static let pillViewFrac: CGFloat = 0.4
        public static let traceLiveRows: Int = 3
        public static let stepTitleChars: Int = 80
        public static let silentRetries: Int = 2
        public static let mentionsPerDrop: Int = 10
        public static let composerHistory: Int = 50
        public static let paletteSessions: Int = 5
        public static let paletteActions: Int = 8
        public static let paletteCommands: Int = 5
        public static let paletteProjects: Int = 3
        public static let paletteSettings: Int = 3
        public static let switcherSessions: Int = 9
        public static let toastLines: Int = 3
        public static let reviewIndexFiles: Int = 10
        public static let reviewRailGroupFrom: Int = 13
        public static let reviewTrackSegments: Int = 28
        public static let reviewFootRows: Int = 16
        public static let reviewNewFileLines: Int = 80
        public static let wrapMaxRows: Int = 6
        public static let wordMarksMaxLines: Int = 8
        public static let filesPerMessage: Int = 10
        public static let trayRows: Int = 2
        public static let galleryTiles: Int = 4
        public static let fileCards: Int = 4
        public static let choiceRows: Int = 2
        public static let thumbPx: Int = 512
        public static let thumbTextures: Int = 24
        public static let previewPx: Int = 2576
        public static let previewLines: Int = 2000
        public static let pasteFileLines: Int = 60
        public static let pasteFileChars: Int = 6000
        public static let stageQuietMs: Int = 300
        public static let agentStepsShown: Int = 8
        public static let agentTaskLines: Int = 6
        public static let agentReportLines: Int = 12
    }

    /// `[motion]`: durations, rates, distances and scales.
    public enum Motion {
        public static let microMs: Int = 90
        public static let fastMs: Int = 140
        public static let baseMs: Int = 200
        public static let slowMs: Int = 320
        public static let pageMs: Int = 420
        public static let settleMs: Int = 450
        public static let introMs: Int = 2000
        public static let introMaxMs: Int = 2200
        public static let streamFps: Int = 30
        public static let streamRevealMs: Int = 160
        public static let ambientFps: Int = 30
        public static let ambientFpsBalanced: Int = 15
        public static let ambientDutyPct: Int = 8
        public static let ambientFloorFps: Int = 20
        public static let ambientFpsUnfocused: Int = 12
        public static let spinnerFps: Int = 8
        public static let spinnerFpsReading: Int = 4
        public static let statusFpsBackground: Int = 4
        public static let shimmerMs: Int = 1400
        public static let workingMs: Int = 1600
        public static let workingTrailMs: Int = 200
        public static let pulseMs: Int = 320
        public static let tooltipDelayMs: Int = 600
        public static let toastMs: Int = 5000
        public static let copiedMs: Int = 1200
        public static let completionDebounceMs: Int = 80
        public static let planDebounceMs: Int = 150
        public static let loadEventsMs: Int = 500
        public static let gripDwellMs: Int = 150
        public static let followMaxSpeed: CGFloat = 3000
        public static let jumpViews: Int = 3
        public static let fadeThroughMs: Int = 120
        public static let rise: CGFloat = 12
        public static let pillRise: CGFloat = 8
        public static let toastSlide: CGFloat = 16
        public static let veil: CGFloat = 48
        public static let pressScale: CGFloat = 0.97
        public static let popScale: CGFloat = 1.15
        public static let pillScale: CGFloat = 0.96
        public static let paletteScale: CGFloat = 0.98

        /// `[motion.easing]`: cubic Bézier control points x1, y1, x2, y2.
        public enum Easing {
            public static let enter: [Double] = [0.16, 1, 0.3, 1]
            public static let inOut: [Double] = [0.65, 0, 0.35, 1]
            public static let exit: [Double] = [0.4, 0, 1, 1]
        }

        /// `[motion.spring]`: response in seconds and damping fraction, as
        /// `.spring(response:dampingFraction:)` takes them.
        public enum Spring {
            public static let snappy: [Double] = [0.22, 0.9]
            public static let smooth: [Double] = [0.35, 1]
            public static let gentle: [Double] = [0.55, 0.85]
        }
    }

    /// `[elevation]`: the three shadows, drawn in the palette's `shadow` layer at
    /// `strength` of its opacity.
    public enum Elevation {
        public static let raised = Shadow(x: 0, y: 1, blur: 3, spread: 0, strength: 0.5)
        public static let overlay = Shadow(x: 0, y: 4, blur: 12, spread: 0, strength: 1)
        public static let modal = Shadow(x: 0, y: 8, blur: 24, spread: 0, strength: 1)
    }

    /// `[low_memory]`: what low-memory mode changes.
    public enum LowMemory {
        public static let transcriptWindow: Int = 100
        public static let transcriptPage: Int = 100
        public static let transcriptRunway: Int = 75
        public static let transcriptPreloadMax: Int = 0
        public static let layoutCacheRows: Int = 64
        public static let keptSessions: Int = 1
        public static let streamFps: Int = 20
        public static let spinnerFps: Int = 4
        public static let shadows: Bool = false
        public static let transitions: Bool = false
        public static let materials: Bool = false
        public static let launch: Bool = false
        public static let launchFadeMs: Int = 200
        public static let highlight: Bool = false
        public static let skeletons: Bool = false
        public static let sleepAfterMin: Int = 3
        public static let thumbnails: Bool = false
    }

    /// `[text_scale]`: the steps of the text size setting.
    public enum TextScale {
        public static let steps: [CGFloat] = [0.85, 0.92, 1, 1.1, 1.25, 1.5]
        public static let `default`: CGFloat = 1
    }

    /// `[type]`: the type scale. A `line` of 0 is the font's own row height.
    public enum TypeScale {
        public static let display = TextStyle(
            size: 28, line: 34, weight: 600, mono: false, tabular: false)
        public static let title = TextStyle(
            size: 20, line: 28, weight: 600, mono: false, tabular: false)
        public static let heading = TextStyle(
            size: 16, line: 24, weight: 600, mono: false, tabular: false)
        public static let subheading = TextStyle(
            size: 14, line: 20, weight: 600, mono: false, tabular: false)
        public static let body = TextStyle(
            size: 14, line: 22, weight: 400, mono: false, tabular: false)
        public static let bodyStrong = TextStyle(
            size: 14, line: 22, weight: 600, mono: false, tabular: false)
        public static let ui = TextStyle(
            size: 13, line: 18, weight: 400, mono: false, tabular: false)
        public static let uiMedium = TextStyle(
            size: 13, line: 18, weight: 500, mono: false, tabular: false)
        public static let uiStrong = TextStyle(
            size: 13, line: 18, weight: 600, mono: false, tabular: false)
        public static let small = TextStyle(
            size: 12, line: 16, weight: 400, mono: false, tabular: false)
        public static let smallStrong = TextStyle(
            size: 12, line: 16, weight: 600, mono: false, tabular: false)
        public static let micro = TextStyle(
            size: 11, line: 14, weight: 500, mono: false, tabular: false)
        public static let code = TextStyle(
            size: 13, line: 20, weight: 400, mono: true, tabular: false)
        public static let codeSmall = TextStyle(
            size: 12, line: 18, weight: 400, mono: true, tabular: false)
        public static let note = TextStyle(
            size: 13, line: 20, weight: 400, mono: false, tabular: false)
        public static let metric = TextStyle(
            size: 22, line: 28, weight: 600, mono: false, tabular: true)
        public static let term = TextStyle(
            size: 13, line: 0, weight: 400, mono: true, tabular: false)
    }

    /// `[font.macos]` and `[font.weight]`.
    public enum Fonts {
        public static let ui = "system"
        public static let mono = "system-monospaced"
        public static let regular = 400
        public static let medium = 500
        public static let semibold = 600
    }

    /// `[syntax]`: the base role of each class of highlighted code.
    public static let syntax: [String: String] = [
        "plain": "code",
        "keyword": "accent",
        "string": "success",
        "number": "tool",
        "type": "tool",
        "func": "user",
        "comment": "thinking",
        "punct": "text_muted",
    ]

    /// `[chart]`: the roles of a custom theme's chart series, in order, and of the
    /// rest.
    public static let chartSeries: [String] = ["accent", "success", "warning", "error", "code"]
    public static let chartOther = "border_strong"

    /// `[chart] ink_ramp`: the opacities of `text` for a stacked meter's categories.
    public static let inkRamp: [Double] = [0.85, 0.65, 0.5, 0.38, 0.28, 0.2]

    /// `[chart.themes]`: each built-in theme's own series colours, in order, and the
    /// rest's, `#rrggbb`.
    public static let chartThemes: [String: (series: [String], other: String)] = [
        "high-contrast": (
            series: ["#7b87db", "#e24d8b", "#7052ea", "#00a888", "#e76624"], other: "#bdbdbd"
        ),
        "low-dark": (
            series: ["#7b87db", "#e24d8b", "#7052ea", "#00a888", "#e76624"], other: "#6a6a76"
        ),
        "low-light": (
            series: ["#3340c2", "#ee7fac", "#8f6ae6", "#00b894", "#f47230"], other: "#85858e"
        ),
        "mono": (
            series: ["#ffffff", "#d0d0d0", "#a8a8a8", "#848484", "#646464"], other: "#333333"
        ),
    ]

    /// `[status]`: colour role and glyph of each session state.
    public static let status: [String: StatusStyle] = [
        "idle": StatusStyle(color: "text_disabled", glyph: nil),
        "starting": StatusStyle(color: "accent", glyph: "half_ring"),
        "running": StatusStyle(color: "accent", glyph: "ring_dot"),
        "needs_approval": StatusStyle(color: "warning", glyph: "diamond_filled"),
        "asked": StatusStyle(color: "warning", glyph: "diamond_dot"),
        "failed": StatusStyle(color: "error", glyph: "cross"),
        "finished": StatusStyle(color: "accent", glyph: "dot"),
        "queued": StatusStyle(color: "text_muted", glyph: "clock"),
        "disconnected": StatusStyle(color: "text_disabled", glyph: "dash"),
    ]

    /// `[icons]`: the icon set, on a 16 x 16 grid.
    public static let icons: [String: IconPaths] = [
        "agents": IconPaths(sf: "point.3.connected.trianglepath.dotted", stroke: "M9.75 3.5 C9.75 4.47 8.97 5.25 8 5.25 C7.03 5.25 6.25 4.47 6.25 3.5 C6.25 2.53 7.03 1.75 8 1.75 C8.97 1.75 9.75 2.53 9.75 3.5 Z M5.25 12.5 C5.25 13.47 4.47 14.25 3.5 14.25 C2.53 14.25 1.75 13.47 1.75 12.5 C1.75 11.53 2.53 10.75 3.5 10.75 C4.47 10.75 5.25 11.53 5.25 12.5 Z M14.25 12.5 C14.25 13.47 13.47 14.25 12.5 14.25 C11.53 14.25 10.75 13.47 10.75 12.5 C10.75 11.53 11.53 10.75 12.5 10.75 C13.47 10.75 14.25 11.53 14.25 12.5 Z M8 5.25 L8 8 M3.5 10.75 L3.5 8 L12.5 8 L12.5 10.75", fill: nil),
        "alert": IconPaths(sf: "exclamationmark.triangle", stroke: "M8 2.5 L14 13 L2 13 Z M8 6.5 L8 9.5", fill: "M8.8 11.25 C8.8 11.69 8.44 12.05 8 12.05 C7.56 12.05 7.2 11.69 7.2 11.25 C7.2 10.81 7.56 10.45 8 10.45 C8.44 10.45 8.8 10.81 8.8 11.25 Z"),
        "archive": IconPaths(sf: "archivebox", stroke: "M3 3 L13 3 C13.55 3 14 3.45 14 4 L14 5 C14 5.55 13.55 6 13 6 L3 6 C2.45 6 2 5.55 2 5 L2 4 C2 3.45 2.45 3 3 3 Z M3 6 L3 12.5 L13 12.5 L13 6 M6.5 9 L9.5 9", fill: nil),
        "arrow_down": IconPaths(sf: "arrow.down", stroke: "M8 3 L8 12.5 M4 8.75 L8 12.75 L12 8.75", fill: nil),
        "arrow_up": IconPaths(sf: "arrow.up", stroke: "M8 13 L8 3.5 M4 7.25 L8 3.25 L12 7.25", fill: nil),
        "attach": IconPaths(sf: "plus.circle", stroke: "M13.75 8 C13.75 11.18 11.18 13.75 8 13.75 C4.82 13.75 2.25 11.18 2.25 8 C2.25 4.82 4.82 2.25 8 2.25 C11.18 2.25 13.75 4.82 13.75 8 Z M8 5.25 L8 10.75 M5.25 8 L10.75 8", fill: nil),
        "chat": IconPaths(sf: "bubble.left", stroke: "M4.5 3 L11.5 3 C12.6 3 13.5 3.9 13.5 5 L13.5 9 C13.5 10.1 12.6 11 11.5 11 L7.75 11 L4.75 13.5 L4.75 11 L4.5 11 C3.4 11 2.5 10.1 2.5 9 L2.5 5 C2.5 3.9 3.4 3 4.5 3 Z", fill: nil),
        "check": IconPaths(sf: "checkmark", stroke: "M3 8.5 L6.5 12 L13 4.5", fill: nil),
        "chevron_down": IconPaths(sf: "chevron.down", stroke: "M3.5 6 L8 10.5 L12.5 6", fill: nil),
        "chevron_left": IconPaths(sf: "chevron.left", stroke: "M10 3.5 L5.5 8 L10 12.5", fill: nil),
        "chevron_right": IconPaths(sf: "chevron.right", stroke: "M6 3.5 L10.5 8 L6 12.5", fill: nil),
        "chevron_up": IconPaths(sf: "chevron.up", stroke: "M3.5 10 L8 5.5 L12.5 10", fill: nil),
        "chip": IconPaths(sf: "cpu", stroke: "M5.5 4 L10.5 4 C11.33 4 12 4.67 12 5.5 L12 10.5 C12 11.33 11.33 12 10.5 12 L5.5 12 C4.67 12 4 11.33 4 10.5 L4 5.5 C4 4.67 4.67 4 5.5 4 Z M6.5 2 L6.5 4 M9.5 2 L9.5 4 M6.5 12 L6.5 14 M9.5 12 L9.5 14 M2 6.5 L4 6.5 M2 9.5 L4 9.5 M12 6.5 L14 6.5 M12 9.5 L14 9.5", fill: nil),
        "clock": IconPaths(sf: "clock", stroke: "M13.75 8 C13.75 11.18 11.18 13.75 8 13.75 C4.82 13.75 2.25 11.18 2.25 8 C2.25 4.82 4.82 2.25 8 2.25 C11.18 2.25 13.75 4.82 13.75 8 Z M8 4.75 L8 8 L10.25 9.5", fill: nil),
        "close": IconPaths(sf: "xmark", stroke: "M4 4 L12 12 M12 4 L4 12", fill: nil),
        "cloud": IconPaths(sf: "cloud", stroke: "M4.5 12.5 C3.1 12.5 2 11.4 2 10 C2 8.7 3 7.65 4.25 7.5 C4.45 5.5 6.05 4 8 4 C9.7 4 11.1 5.1 11.6 6.6 C13 6.75 14 7.95 14 9.5 C14 11.2 12.7 12.5 11 12.5 Z", fill: nil),
        "collapse": IconPaths(sf: "arrow.down.right.and.arrow.up.left", stroke: "M13.25 6.75 L9.25 6.75 L9.25 2.75 M9.25 6.75 L13.5 2.5 M2.75 9.25 L6.75 9.25 L6.75 13.25 M6.75 9.25 L2.5 13.5", fill: nil),
        "context": IconPaths(sf: "square.stack.3d.up", stroke: "M3.5 2.75 L12.5 2.75 C13.05 2.75 13.5 3.2 13.5 3.75 L13.5 4.5 C13.5 5.05 13.05 5.5 12.5 5.5 L3.5 5.5 C2.95 5.5 2.5 5.05 2.5 4.5 L2.5 3.75 C2.5 3.2 2.95 2.75 3.5 2.75 Z M3.5 6.6 L9 6.6 C9.55 6.6 10 7.05 10 7.6 L10 8.35 C10 8.9 9.55 9.35 9 9.35 L3.5 9.35 C2.95 9.35 2.5 8.9 2.5 8.35 L2.5 7.6 C2.5 7.05 2.95 6.6 3.5 6.6 Z M3.5 10.5 L6 10.5 C6.55 10.5 7 10.95 7 11.5 L7 12.25 C7 12.8 6.55 13.25 6 13.25 L3.5 13.25 C2.95 13.25 2.5 12.8 2.5 12.25 L2.5 11.5 C2.5 10.95 2.95 10.5 3.5 10.5 Z", fill: nil),
        "contrast": IconPaths(sf: "circle.lefthalf.filled", stroke: "M13.75 8 C13.75 11.18 11.18 13.75 8 13.75 C4.82 13.75 2.25 11.18 2.25 8 C2.25 4.82 4.82 2.25 8 2.25 C11.18 2.25 13.75 4.82 13.75 8 Z", fill: "M8 2.25 C4.82 2.25 2.25 4.82 2.25 8 C2.25 11.18 4.82 13.75 8 13.75 Z"),
        "copy": IconPaths(sf: "doc.on.doc", stroke: "M7 5.5 L12 5.5 C12.83 5.5 13.5 6.17 13.5 7 L13.5 12 C13.5 12.83 12.83 13.5 12 13.5 L7 13.5 C6.17 13.5 5.5 12.83 5.5 12 L5.5 7 C5.5 6.17 6.17 5.5 7 5.5 Z M10.5 5.5 L10.5 4 C10.5 3.17 9.83 2.5 9 2.5 L4 2.5 C3.17 2.5 2.5 3.17 2.5 4 L2.5 9 C2.5 9.83 3.17 10.5 4 10.5 L5.5 10.5", fill: nil),
        "diff": IconPaths(sf: "plus.forwardslash.minus", stroke: "M8 2.5 L8 7.5 M5.5 5 L10.5 5 M5.5 11.5 L10.5 11.5", fill: nil),
        "download": IconPaths(sf: "arrow.down.to.line", stroke: "M8 2.5 L8 10 M4.75 7 L8 10.25 L11.25 7 M3 13.5 L13 13.5", fill: nil),
        "edit": IconPaths(sf: "pencil", stroke: "M3 13 L3.5 10.5 L10.5 3.5 L12.5 5.5 L5.5 12.5 Z M9.25 4.75 L11.25 6.75", fill: nil),
        "enter": IconPaths(sf: "return", stroke: "M12.5 4 L12.5 8.5 C12.5 9.33 11.83 10 11 10 L4 10 M6.5 7.5 L4 10 L6.5 12.5", fill: nil),
        "error": IconPaths(sf: "xmark.circle", stroke: "M13.75 8 C13.75 11.18 11.18 13.75 8 13.75 C4.82 13.75 2.25 11.18 2.25 8 C2.25 4.82 4.82 2.25 8 2.25 C11.18 2.25 13.75 4.82 13.75 8 Z M5.9 5.9 L10.1 10.1 M10.1 5.9 L5.9 10.1", fill: nil),
        "expand": IconPaths(sf: "arrow.up.left.and.arrow.down.right", stroke: "M9.25 2.75 L13.25 2.75 L13.25 6.75 M13.25 2.75 L9 7 M6.75 13.25 L2.75 13.25 L2.75 9.25 M2.75 13.25 L7 9", fill: nil),
        "external": IconPaths(sf: "arrow.up.right", stroke: "M6.5 9.5 L12.5 3.5 M8 3.5 L12.5 3.5 L12.5 8 M10.5 10 L10.5 12.5 L3.5 12.5 L3.5 5.5 L6 5.5", fill: nil),
        "eye": IconPaths(sf: "eye", stroke: "M1.75 8 C3.25 5.25 5.4 3.75 8 3.75 C10.6 3.75 12.75 5.25 14.25 8 C12.75 10.75 10.6 12.25 8 12.25 C5.4 12.25 3.25 10.75 1.75 8 Z M10 8 C10 9.1 9.1 10 8 10 C6.9 10 6 9.1 6 8 C6 6.9 6.9 6 8 6 C9.1 6 10 6.9 10 8 Z", fill: nil),
        "eye_off": IconPaths(sf: "eye.slash", stroke: "M1.75 8 C3.25 5.25 5.4 3.75 8 3.75 C10.6 3.75 12.75 5.25 14.25 8 C12.75 10.75 10.6 12.25 8 12.25 C5.4 12.25 3.25 10.75 1.75 8 Z M10 8 C10 9.1 9.1 10 8 10 C6.9 10 6 9.1 6 8 C6 6.9 6.9 6 8 6 C9.1 6 10 6.9 10 8 Z M3 13.5 L13 2.5", fill: nil),
        "file": IconPaths(sf: "doc", stroke: "M4 2.5 L9.5 2.5 L12.5 5.5 L12.5 13.5 L4 13.5 Z M9.5 2.5 L9.5 5.5 L12.5 5.5", fill: nil),
        "filter": IconPaths(sf: "line.3.horizontal.decrease", stroke: "M2.5 4.5 L13.5 4.5 M4.5 8 L11.5 8 M6.5 11.5 L9.5 11.5", fill: nil),
        "folder": IconPaths(sf: "folder", stroke: "M2.5 4 L6.5 4 L8 5.75 L13.5 5.75 L13.5 12.5 L2.5 12.5 Z", fill: nil),
        "fork": IconPaths(sf: "arrow.triangle.branch", stroke: "M6.25 3.5 C6.25 4.19 5.69 4.75 5 4.75 C4.31 4.75 3.75 4.19 3.75 3.5 C3.75 2.81 4.31 2.25 5 2.25 C5.69 2.25 6.25 2.81 6.25 3.5 Z M6.25 12.5 C6.25 13.19 5.69 13.75 5 13.75 C4.31 13.75 3.75 13.19 3.75 12.5 C3.75 11.81 4.31 11.25 5 11.25 C5.69 11.25 6.25 11.81 6.25 12.5 Z M12.25 3.5 C12.25 4.19 11.69 4.75 11 4.75 C10.31 4.75 9.75 4.19 9.75 3.5 C9.75 2.81 10.31 2.25 11 2.25 C11.69 2.25 12.25 2.81 12.25 3.5 Z M5 4.75 L5 11.25 M11 4.75 L11 6 C11 8 9.5 9 5 10", fill: nil),
        "globe": IconPaths(sf: "globe", stroke: "M13.75 8 C13.75 11.18 11.18 13.75 8 13.75 C4.82 13.75 2.25 11.18 2.25 8 C2.25 4.82 4.82 2.25 8 2.25 C11.18 2.25 13.75 4.82 13.75 8 Z M10.5 8 C10.5 11.18 9.38 13.75 8 13.75 C6.62 13.75 5.5 11.18 5.5 8 C5.5 4.82 6.62 2.25 8 2.25 C9.38 2.25 10.5 4.82 10.5 8 Z M2.25 8 L13.75 8", fill: nil),
        "image": IconPaths(sf: "photo", stroke: "M4 3 L12 3 C13.1 3 14 3.9 14 5 L14 11 C14 12.1 13.1 13 12 13 L4 13 C2.9 13 2 12.1 2 11 L2 5 C2 3.9 2.9 3 4 3 Z M2.5 11.5 L6 8 L9 11 L10.5 9.5 L13.5 12.5 M11.5 6 C11.5 6.55 11.05 7 10.5 7 C9.95 7 9.5 6.55 9.5 6 C9.5 5.45 9.95 5 10.5 5 C11.05 5 11.5 5.45 11.5 6 Z", fill: nil),
        "info": IconPaths(sf: "info.circle", stroke: "M13.75 8 C13.75 11.18 11.18 13.75 8 13.75 C4.82 13.75 2.25 11.18 2.25 8 C2.25 4.82 4.82 2.25 8 2.25 C11.18 2.25 13.75 4.82 13.75 8 Z M8 7.5 L8 11", fill: "M8.8 5.25 C8.8 5.69 8.44 6.05 8 6.05 C7.56 6.05 7.2 5.69 7.2 5.25 C7.2 4.81 7.56 4.45 8 4.45 C8.44 4.45 8.8 4.81 8.8 5.25 Z"),
        "inspector": IconPaths(sf: "sidebar.right", stroke: "M4 3 L12 3 C13.1 3 14 3.9 14 5 L14 11 C14 12.1 13.1 13 12 13 L4 13 C2.9 13 2 12.1 2 11 L2 5 C2 3.9 2.9 3 4 3 Z M10 3 L10 13", fill: nil),
        "key": IconPaths(sf: "key", stroke: "M8.25 10.5 C8.25 12.02 7.02 13.25 5.5 13.25 C3.98 13.25 2.75 12.02 2.75 10.5 C2.75 8.98 3.98 7.75 5.5 7.75 C7.02 7.75 8.25 8.98 8.25 10.5 Z M7.5 8.5 L13 3 M11 5 L12.75 6.75 M9.25 6.75 L10.5 8", fill: nil),
        "keyboard": IconPaths(sf: "keyboard", stroke: "M3.25 4 L12.75 4 C13.58 4 14.25 4.67 14.25 5.5 L14.25 10.5 C14.25 11.33 13.58 12 12.75 12 L3.25 12 C2.42 12 1.75 11.33 1.75 10.5 L1.75 5.5 C1.75 4.67 2.42 4 3.25 4 Z M5.5 9.6 L10.5 9.6", fill: "M5.5 6.9 C5.5 7.31 5.16 7.65 4.75 7.65 C4.34 7.65 4 7.31 4 6.9 C4 6.49 4.34 6.15 4.75 6.15 C5.16 6.15 5.5 6.49 5.5 6.9 Z M8.75 6.9 C8.75 7.31 8.41 7.65 8 7.65 C7.59 7.65 7.25 7.31 7.25 6.9 C7.25 6.49 7.59 6.15 8 6.15 C8.41 6.15 8.75 6.49 8.75 6.9 Z M12 6.9 C12 7.31 11.66 7.65 11.25 7.65 C10.84 7.65 10.5 7.31 10.5 6.9 C10.5 6.49 10.84 6.15 11.25 6.15 C11.66 6.15 12 6.49 12 6.9 Z"),
        "laptop": IconPaths(sf: "laptopcomputer", stroke: "M4.5 3.5 L11.5 3.5 C12.05 3.5 12.5 3.95 12.5 4.5 L12.5 9 C12.5 9.55 12.05 10 11.5 10 L4.5 10 C3.95 10 3.5 9.55 3.5 9 L3.5 4.5 C3.5 3.95 3.95 3.5 4.5 3.5 Z M1.75 12.25 L14.25 12.25", fill: nil),
        "logo": IconPaths(sf: nil, stroke: nil, fill: "M8.75 4.5 L9.043 4.529 L9.324 4.614 L9.583 4.753 L9.811 4.939 L9.997 5.167 L10.136 5.426 L10.221 5.707 L10.25 6 L10.221 6.293 L10.136 6.574 L9.997 6.833 L9.811 7.061 L9.583 7.247 L9.324 7.386 L9.043 7.471 L8.75 7.5 L1.75 7.5 L1.457 7.471 L1.176 7.386 L0.917 7.247 L0.689 7.061 L0.503 6.833 L0.364 6.574 L0.279 6.293 L0.25 6 L0.279 5.707 L0.364 5.426 L0.503 5.167 L0.689 4.939 L0.917 4.753 L1.176 4.614 L1.457 4.529 L1.75 4.5 Z M12.9 11.75 L1.65 11.75 L1.328 11.718 L1.019 11.624 L0.733 11.472 L0.483 11.267 L0.278 11.017 L0.126 10.731 L0.032 10.422 L0 10.1 L0 9.9 L0.032 9.578 L0.126 9.269 L0.278 8.983 L0.483 8.733 L0.733 8.528 L1.019 8.376 L1.328 8.282 L1.65 8.25 L12.9 8.25 Z M16 10 L16 10.1 L15.968 10.422 L15.874 10.731 L15.731 10.999 L14.982 10.567 L15.134 10 Z M15.939 10.519 L15.874 10.731 L15.722 11.017 L15.517 11.267 L15.379 11.379 L14.802 10.802 L15.095 10.293 Z M15.731 10.999 L15.722 11.017 L15.517 11.267 L15.267 11.472 L14.981 11.624 L14.944 11.636 L14.567 10.982 L14.982 10.567 Z M15.379 11.379 L15.267 11.472 L14.981 11.624 L14.672 11.718 L14.466 11.739 L14.293 11.095 L14.802 10.802 Z M14.944 11.636 L14.672 11.718 L14.35 11.75 L14 11.75 L14 11.134 L14.567 10.982 Z M14.466 11.739 L14.35 11.75 L13.531 11.75 L13.707 11.095 L14.293 11.095 Z M14 11.75 L12.99 11.75 L13.433 10.982 L14 11.134 Z M13.707 11.095 L13.531 11.75 L12.25 11.75 L13.198 10.802 Z M13.433 10.982 L12.99 11.75 L11.9 11.75 L11.9 11.212 L13.018 10.567 Z M13.198 10.802 L12.25 11.75 L11.9 11.75 L11.9 10.563 L12.905 10.293 Z M13.018 10.567 L11.9 11.212 L11.9 10 L12.866 10 Z M12.905 10.293 L11.9 10.563 L11.9 9.437 L12.905 9.707 Z M12.866 10 L11.9 10 L11.9 8.788 L13.018 9.433 Z M12.905 9.707 L11.9 9.437 L11.9 8.25 L12.25 8.25 L13.198 9.198 Z M13.018 9.433 L11.9 8.788 L11.9 8.25 L12.99 8.25 L13.433 9.018 Z M13.198 9.198 L12.25 8.25 L13.531 8.25 L13.707 8.905 Z M13.433 9.018 L12.99 8.25 L14 8.25 L14 8.866 Z M14.35 8.25 L14.466 8.261 L14.293 8.905 L13.707 8.905 L13.531 8.25 Z M14.35 8.25 L14.672 8.282 L14.944 8.364 L14.567 9.018 L14 8.866 L14 8.25 Z M14.466 8.261 L14.672 8.282 L14.981 8.376 L15.267 8.528 L15.379 8.621 L14.802 9.198 L14.293 8.905 Z M14.944 8.364 L14.981 8.376 L15.267 8.528 L15.517 8.733 L15.722 8.983 L15.731 9.001 L14.982 9.433 L14.567 9.018 Z M15.379 8.621 L15.517 8.733 L15.722 8.983 L15.874 9.269 L15.939 9.481 L15.095 9.707 L14.802 9.198 Z M15.731 9.001 L15.874 9.269 L15.968 9.578 L16 9.9 L16 10 L15.134 10 L14.982 9.433 Z M15.939 9.481 L15.968 9.578 L16 9.9 L16 10.1 L15.968 10.422 L15.939 10.519 L15.095 10.293 L15.095 9.707 Z"),
        "more": IconPaths(sf: "ellipsis", stroke: nil, fill: "M4.65 8 C4.65 8.64 4.14 9.15 3.5 9.15 C2.86 9.15 2.35 8.64 2.35 8 C2.35 7.36 2.86 6.85 3.5 6.85 C4.14 6.85 4.65 7.36 4.65 8 Z M9.15 8 C9.15 8.64 8.64 9.15 8 9.15 C7.36 9.15 6.85 8.64 6.85 8 C6.85 7.36 7.36 6.85 8 6.85 C8.64 6.85 9.15 7.36 9.15 8 Z M13.65 8 C13.65 8.64 13.14 9.15 12.5 9.15 C11.86 9.15 11.35 8.64 11.35 8 C11.35 7.36 11.86 6.85 12.5 6.85 C13.14 6.85 13.65 7.36 13.65 8 Z"),
        "offline": IconPaths(sf: "wifi.slash", stroke: "M4.5 12.5 C3.1 12.5 2 11.4 2 10 C2 8.7 3 7.65 4.25 7.5 C4.45 5.5 6.05 4 8 4 C9.7 4 11.1 5.1 11.6 6.6 C13 6.75 14 7.95 14 9.5 C14 11.2 12.7 12.5 11 12.5 Z M3 14 L13 2.5", fill: nil),
        "paperclip": IconPaths(sf: "paperclip", stroke: "M10.05 5.13 L6.03 9.15 C5.46 9.72 5.46 10.62 6.03 11.2 C6.61 11.77 7.51 11.77 8.08 11.2 L12.1 7.18 C13.08 6.2 13.08 4.64 12.1 3.65 C11.12 2.67 9.56 2.67 8.57 3.65 L4.23 8 C2.83 9.39 2.83 11.61 4.23 13 C5.62 14.4 7.84 14.4 9.23 13 L12.51 9.72", fill: nil),
        "pause": IconPaths(sf: "pause.fill", stroke: "M6 3.5 L6 12.5 M10 3.5 L10 12.5", fill: nil),
        "pin": IconPaths(sf: "pin", stroke: "M6 2.5 L10 2.5 L9.5 7 L11.5 9.5 L4.5 9.5 L6.5 7 Z M8 9.5 L8 13.5", fill: nil),
        "plan": IconPaths(sf: "checklist", stroke: "M2.5 4.5 L4 6 L6.5 3 M9 4.5 L13.5 4.5 M2.5 10.5 L4 12 L6.5 9 M9 10.5 L13.5 10.5", fill: nil),
        "play": IconPaths(sf: "play.fill", stroke: "M5 3.5 L12.5 8 L5 12.5 Z", fill: nil),
        "plus": IconPaths(sf: "plus", stroke: "M8 3 L8 13 M3 8 L13 8", fill: nil),
        "question": IconPaths(sf: "questionmark.circle", stroke: "M13.75 8 C13.75 11.18 11.18 13.75 8 13.75 C4.82 13.75 2.25 11.18 2.25 8 C2.25 4.82 4.82 2.25 8 2.25 C11.18 2.25 13.75 4.82 13.75 8 Z M6.3 6.4 C6.3 5.4 7.05 4.75 8 4.75 C8.95 4.75 9.7 5.4 9.7 6.3 C9.7 7.5 8 7.6 8 9", fill: "M8.8 11 C8.8 11.44 8.44 11.8 8 11.8 C7.56 11.8 7.2 11.44 7.2 11 C7.2 10.56 7.56 10.2 8 10.2 C8.44 10.2 8.8 10.56 8.8 11 Z"),
        "refresh": IconPaths(sf: "arrow.clockwise", stroke: "M13.5 8 C13.5 11.04 11.04 13.5 8 13.5 C4.96 13.5 2.5 11.04 2.5 8 C2.5 4.96 4.96 2.5 8 2.5 C9.7 2.5 11.3 3.2 12.5 4.35 L13.5 5.35 M13.5 2.25 L13.5 5.35 L10.4 5.35", fill: nil),
        "search": IconPaths(sf: "magnifyingglass", stroke: "M11.25 7 C11.25 9.35 9.35 11.25 7 11.25 C4.65 11.25 2.75 9.35 2.75 7 C2.75 4.65 4.65 2.75 7 2.75 C9.35 2.75 11.25 4.65 11.25 7 Z M10.1 10.1 L13.5 13.5", fill: nil),
        "server": IconPaths(sf: "server.rack", stroke: "M3.5 3 L12.5 3 C13.05 3 13.5 3.45 13.5 4 L13.5 6 C13.5 6.55 13.05 7 12.5 7 L3.5 7 C2.95 7 2.5 6.55 2.5 6 L2.5 4 C2.5 3.45 2.95 3 3.5 3 Z M3.5 9 L12.5 9 C13.05 9 13.5 9.45 13.5 10 L13.5 12 C13.5 12.55 13.05 13 12.5 13 L3.5 13 C2.95 13 2.5 12.55 2.5 12 L2.5 10 C2.5 9.45 2.95 9 3.5 9 Z", fill: "M5.75 5 C5.75 5.41 5.41 5.75 5 5.75 C4.59 5.75 4.25 5.41 4.25 5 C4.25 4.59 4.59 4.25 5 4.25 C5.41 4.25 5.75 4.59 5.75 5 Z M5.75 11 C5.75 11.41 5.41 11.75 5 11.75 C4.59 11.75 4.25 11.41 4.25 11 C4.25 10.59 4.59 10.25 5 10.25 C5.41 10.25 5.75 10.59 5.75 11 Z"),
        "settings": IconPaths(sf: "gearshape", stroke: "M2.5 5 L4.25 5 M7.75 5 C7.75 5.97 6.97 6.75 6 6.75 C5.03 6.75 4.25 5.97 4.25 5 C4.25 4.03 5.03 3.25 6 3.25 C6.97 3.25 7.75 4.03 7.75 5 Z M7.75 5 L13.5 5 M2.5 11 L8.25 11 M11.75 11 C11.75 11.97 10.97 12.75 10 12.75 C9.03 12.75 8.25 11.97 8.25 11 C8.25 10.03 9.03 9.25 10 9.25 C10.97 9.25 11.75 10.03 11.75 11 Z M11.75 11 L13.5 11", fill: nil),
        "shield": IconPaths(sf: "shield", stroke: "M8 2 L13 4 L13 8 C13 11 10.9 13.2 8 14.25 C5.1 13.2 3 11 3 8 L3 4 Z", fill: nil),
        "sidebar": IconPaths(sf: "sidebar.left", stroke: "M4 3 L12 3 C13.1 3 14 3.9 14 5 L14 11 C14 12.1 13.1 13 12 13 L4 13 C2.9 13 2 12.1 2 11 L2 5 C2 3.9 2.9 3 4 3 Z M6 3 L6 13", fill: nil),
        "skill": IconPaths(sf: "book.closed", stroke: "M3 3.5 C5 3 6.75 3.25 8 4.25 C9.25 3.25 11 3 13 3.5 L13 12.5 C11 12 9.25 12.25 8 13.25 C6.75 12.25 5 12 3 12.5 Z M8 4.25 L8 13.25", fill: nil),
        "stop": IconPaths(sf: "stop.fill", stroke: nil, fill: "M5.75 4.25 L10.25 4.25 C11.08 4.25 11.75 4.92 11.75 5.75 L11.75 10.25 C11.75 11.08 11.08 11.75 10.25 11.75 L5.75 11.75 C4.92 11.75 4.25 11.08 4.25 10.25 L4.25 5.75 C4.25 4.92 4.92 4.25 5.75 4.25 Z"),
        "terminal": IconPaths(sf: "terminal", stroke: "M4 3 L12 3 C13.1 3 14 3.9 14 5 L14 11 C14 12.1 13.1 13 12 13 L4 13 C2.9 13 2 12.1 2 11 L2 5 C2 3.9 2.9 3 4 3 Z M4.75 6.25 L6.75 8 L4.75 9.75 M8.25 9.75 L11 9.75", fill: nil),
        "thought": IconPaths(sf: nil, stroke: nil, fill: "M9.3 4.5 C9.3 5.22 8.72 5.8 8 5.8 C7.28 5.8 6.7 5.22 6.7 4.5 C6.7 3.78 7.28 3.2 8 3.2 C8.72 3.2 9.3 3.78 9.3 4.5 Z M5.8 11 C5.8 11.72 5.22 12.3 4.5 12.3 C3.78 12.3 3.2 11.72 3.2 11 C3.2 10.28 3.78 9.7 4.5 9.7 C5.22 9.7 5.8 10.28 5.8 11 Z M12.8 11 C12.8 11.72 12.22 12.3 11.5 12.3 C10.78 12.3 10.2 11.72 10.2 11 C10.2 10.28 10.78 9.7 11.5 9.7 C12.22 9.7 12.8 10.28 12.8 11 Z"),
        "trash": IconPaths(sf: "trash", stroke: "M3 4.5 L13 4.5 M6 4.5 L6 3 L10 3 L10 4.5 M4.5 4.5 L5.25 13 L10.75 13 L11.5 4.5 M7 7 L7 10.5 M9 7 L9 10.5", fill: nil),
        "undo": IconPaths(sf: "arrow.uturn.backward", stroke: "M6 3.5 L2.75 6.75 L6 10 M2.75 6.75 L9.5 6.75 C11.7 6.75 13.5 8.2 13.5 10 C13.5 11.8 11.7 13 9.5 13 L8 13", fill: nil),
        "usage": IconPaths(sf: "chart.bar", stroke: "M2.5 13.5 L13.5 13.5 M4.5 11 L4.5 8.5 M8 11 L8 4.5 M11.5 11 L11.5 6.5", fill: nil),
    ]

    /// `[glyphs]`: status and to-do glyphs, on a 12 x 12 grid.
    public static let glyphs: [String: IconPaths] = [
        "agents": IconPaths(sf: nil, stroke: "M7.5 2.75 C7.5 3.58 6.83 4.25 6 4.25 C5.17 4.25 4.5 3.58 4.5 2.75 C4.5 1.92 5.17 1.25 6 1.25 C6.83 1.25 7.5 1.92 7.5 2.75 Z M4.25 9.25 C4.25 10.08 3.58 10.75 2.75 10.75 C1.92 10.75 1.25 10.08 1.25 9.25 C1.25 8.42 1.92 7.75 2.75 7.75 C3.58 7.75 4.25 8.42 4.25 9.25 Z M10.75 9.25 C10.75 10.08 10.08 10.75 9.25 10.75 C8.42 10.75 7.75 10.08 7.75 9.25 C7.75 8.42 8.42 7.75 9.25 7.75 C10.08 7.75 10.75 8.42 10.75 9.25 Z M6 4.25 L6 6 M2.75 7.75 L2.75 6 L9.25 6 L9.25 7.75", fill: nil),
        "check": IconPaths(sf: nil, stroke: "M2.25 6.25 L4.75 8.75 L9.75 3.5", fill: nil),
        "clock": IconPaths(sf: nil, stroke: "M10.25 6 C10.25 8.35 8.35 10.25 6 10.25 C3.65 10.25 1.75 8.35 1.75 6 C1.75 3.65 3.65 1.75 6 1.75 C8.35 1.75 10.25 3.65 10.25 6 Z M6 3.75 L6 6 L7.75 7", fill: nil),
        "cross": IconPaths(sf: nil, stroke: "M2.75 2.75 L9.25 9.25 M9.25 2.75 L2.75 9.25", fill: nil),
        "dash": IconPaths(sf: nil, stroke: "M2.5 6 L9.5 6", fill: nil),
        "diamond_dot": IconPaths(sf: nil, stroke: "M6 1.75 L10.25 6 L6 10.25 L1.75 6 Z", fill: "M7.25 6 C7.25 6.69 6.69 7.25 6 7.25 C5.31 7.25 4.75 6.69 4.75 6 C4.75 5.31 5.31 4.75 6 4.75 C6.69 4.75 7.25 5.31 7.25 6 Z"),
        "diamond_filled": IconPaths(sf: nil, stroke: nil, fill: "M6 1.25 L10.75 6 L6 10.75 L1.25 6 Z"),
        "dot": IconPaths(sf: nil, stroke: nil, fill: "M9 6 C9 7.66 7.66 9 6 9 C4.34 9 3 7.66 3 6 C3 4.34 4.34 3 6 3 C7.66 3 9 4.34 9 6 Z"),
        "half_ring": IconPaths(sf: nil, stroke: "M1.75 6 C1.75 3.65 3.65 1.75 6 1.75 C8.35 1.75 10.25 3.65 10.25 6", fill: nil),
        "ring_dot": IconPaths(sf: nil, stroke: "M10.25 6 C10.25 8.35 8.35 10.25 6 10.25 C3.65 10.25 1.75 8.35 1.75 6 C1.75 3.65 3.65 1.75 6 1.75 C8.35 1.75 10.25 3.65 10.25 6 Z", fill: "M7.75 6 C7.75 6.97 6.97 7.75 6 7.75 C5.03 7.75 4.25 6.97 4.25 6 C4.25 5.03 5.03 4.25 6 4.25 C6.97 4.25 7.75 5.03 7.75 6 Z"),
        "spinner": IconPaths(sf: nil, stroke: "M6 1.75 C8.35 1.75 10.25 3.65 10.25 6 C10.25 8.35 8.35 10.25 6 10.25 C3.65 10.25 1.75 8.35 1.75 6", fill: nil),
        "todo_pending": IconPaths(sf: nil, stroke: "M10.25 6 C10.25 8.35 8.35 10.25 6 10.25 C3.65 10.25 1.75 8.35 1.75 6 C1.75 3.65 3.65 1.75 6 1.75 C8.35 1.75 10.25 3.65 10.25 6 Z", fill: nil),
        "todo_progress": IconPaths(sf: nil, stroke: "M10.25 6 C10.25 8.35 8.35 10.25 6 10.25 C3.65 10.25 1.75 8.35 1.75 6 C1.75 3.65 3.65 1.75 6 1.75 C8.35 1.75 10.25 3.65 10.25 6 Z", fill: "M6 1.75 C3.65 1.75 1.75 3.65 1.75 6 C1.75 8.35 3.65 10.25 6 10.25 Z"),
        "wrap": IconPaths(sf: nil, stroke: "M2.5 3 L2.5 6.5 C2.5 7.6 3.4 8.5 4.5 8.5 L9.5 8.5 M7.5 6.5 L9.5 8.5 L7.5 10.5", fill: nil),
    ]

    /// One shadow: offset, blur and spread in points, and the share of the `shadow`
    /// layer's opacity it is drawn at.
    public struct Shadow: Hashable, Sendable {
        public let x: CGFloat
        public let y: CGFloat
        public let blur: CGFloat
        public let spread: CGFloat
        public let strength: Double
    }

    /// One step of the type scale. `weight` is 400, 500 or 600.
    public struct TextStyle: Hashable, Sendable {
        public let size: CGFloat
        public let line: CGFloat
        public let weight: Int
        public let mono: Bool
        public let tabular: Bool
    }

    /// How a session state is drawn: a colour role and a glyph, or none.
    public struct StatusStyle: Hashable, Sendable {
        public let color: String
        public let glyph: String?
    }

    /// `[size.fixed]`: the same in both densities.
    public struct FixedSizes: Hashable, Sendable {
        public let icon: CGFloat
        public let iconSm: CGFloat
        public let iconLg: CGFloat
        public let hitMin: CGFloat
        public let chip: CGFloat
        public let badge: CGFloat
        public let statusGlyph: CGFloat
        public let scrollbar: CGFloat
        public let resizeGrip: CGFloat
        public let progress: CGFloat
        public let meterBarW: CGFloat
        public let meterBarH: CGFloat
        public let fitBar: CGFloat
        public let loadStage: CGFloat
        public let loadStageGap: CGFloat
        public let loadLabelGap: CGFloat
        public let statTile: CGFloat
        public let stackedBar: CGFloat
        public let fileTileMin: CGFloat
        public let fileTileMax: CGFloat
        public let fileCardW: CGFloat
        public let galleryTile: CGFloat
        public let galleryOneW: CGFloat
        public let galleryOneH: CGFloat
        public let galleryMin: CGFloat

        public init(icon: CGFloat, iconSm: CGFloat, iconLg: CGFloat, hitMin: CGFloat, chip: CGFloat, badge: CGFloat, statusGlyph: CGFloat, scrollbar: CGFloat, resizeGrip: CGFloat, progress: CGFloat, meterBarW: CGFloat, meterBarH: CGFloat, fitBar: CGFloat, loadStage: CGFloat, loadStageGap: CGFloat, loadLabelGap: CGFloat, statTile: CGFloat, stackedBar: CGFloat, fileTileMin: CGFloat, fileTileMax: CGFloat, fileCardW: CGFloat, galleryTile: CGFloat, galleryOneW: CGFloat, galleryOneH: CGFloat, galleryMin: CGFloat) {
            self.icon = icon
            self.iconSm = iconSm
            self.iconLg = iconLg
            self.hitMin = hitMin
            self.chip = chip
            self.badge = badge
            self.statusGlyph = statusGlyph
            self.scrollbar = scrollbar
            self.resizeGrip = resizeGrip
            self.progress = progress
            self.meterBarW = meterBarW
            self.meterBarH = meterBarH
            self.fitBar = fitBar
            self.loadStage = loadStage
            self.loadStageGap = loadStageGap
            self.loadLabelGap = loadLabelGap
            self.statTile = statTile
            self.stackedBar = stackedBar
            self.fileTileMin = fileTileMin
            self.fileTileMax = fileTileMax
            self.fileCardW = fileCardW
            self.galleryTile = galleryTile
            self.galleryOneW = galleryOneW
            self.galleryOneH = galleryOneH
            self.galleryMin = galleryMin
        }
    }

}

/// Settings › Appearance › Density. Compact swaps the size table and nothing else.
public enum Density: String, Codable, Hashable, Sendable, CaseIterable {
    case comfortable
    case compact
}

/// The heights and paddings of one density.
public struct SizeSet: Hashable, Sendable {
    public let control: CGFloat
    public let controlLg: CGFloat
    public let input: CGFloat
    public let row: CGFloat
    public let sessionRow: CGFloat
    public let projectRow: CGFloat
    public let header: CGFloat
    public let tabBar: CGFloat
    public let statusLine: CGFloat
    public let toolRow: CGFloat
    public let paletteRow: CGFloat
    public let bodyLine: CGFloat
    public let blockGap: CGFloat
    public let turnGap: CGFloat
    public let stepGap: CGFloat
    public let composerPad: CGFloat
    public let cardPad: CGFloat
    public let reviewSummary: CGFloat
    public let reviewIndexRow: CGFloat
    public let reviewFile: CGFloat
    public let reviewHunk: CGFloat
    public let reviewSend: CGFloat
    public let settingsRow: CGFloat
    public let fileTile: CGFloat
    public let fileWell: CGFloat
    public let fileCard: CGFloat
    public let agentRow: CGFloat

    public init(control: CGFloat, controlLg: CGFloat, input: CGFloat, row: CGFloat, sessionRow: CGFloat, projectRow: CGFloat, header: CGFloat, tabBar: CGFloat, statusLine: CGFloat, toolRow: CGFloat, paletteRow: CGFloat, bodyLine: CGFloat, blockGap: CGFloat, turnGap: CGFloat, stepGap: CGFloat, composerPad: CGFloat, cardPad: CGFloat, reviewSummary: CGFloat, reviewIndexRow: CGFloat, reviewFile: CGFloat, reviewHunk: CGFloat, reviewSend: CGFloat, settingsRow: CGFloat, fileTile: CGFloat, fileWell: CGFloat, fileCard: CGFloat, agentRow: CGFloat) {
        self.control = control
        self.controlLg = controlLg
        self.input = input
        self.row = row
        self.sessionRow = sessionRow
        self.projectRow = projectRow
        self.header = header
        self.tabBar = tabBar
        self.statusLine = statusLine
        self.toolRow = toolRow
        self.paletteRow = paletteRow
        self.bodyLine = bodyLine
        self.blockGap = blockGap
        self.turnGap = turnGap
        self.stepGap = stepGap
        self.composerPad = composerPad
        self.cardPad = cardPad
        self.reviewSummary = reviewSummary
        self.reviewIndexRow = reviewIndexRow
        self.reviewFile = reviewFile
        self.reviewHunk = reviewHunk
        self.reviewSend = reviewSend
        self.settingsRow = settingsRow
        self.fileTile = fileTile
        self.fileWell = fileWell
        self.fileCard = fileCard
        self.agentRow = agentRow
    }
}

/// An icon or glyph: the SF Symbol shown in its place, or nil to draw the paths. Path
/// data uses only absolute M, L, C and Z; `stroke` is drawn 1.5 wide, `fill` filled.
public struct IconPaths: Hashable, Sendable {
    public let sf: String?
    public let stroke: String?
    public let fill: String?
}

/// A colour as 8-bit sRGB channels, coded as `#rrggbb`.
public struct Rgb: Codable, Hashable, Sendable {
    public var r: UInt8
    public var g: UInt8
    public var b: UInt8

    public init(_ r: UInt8, _ g: UInt8, _ b: UInt8) {
        self.r = r
        self.g = g
        self.b = b
    }

    /// `#rrggbb`, or nil.
    public init?(hex: String) {
        guard hex.count == 7, hex.first == "#", let v = UInt32(hex.dropFirst(), radix: 16)
        else { return nil }
        self.init(UInt8(truncatingIfNeeded: v >> 16), UInt8(truncatingIfNeeded: v >> 8), UInt8(truncatingIfNeeded: v))
    }

    /// `#rrggbb`.
    public var hex: String {
        let digits = Array("0123456789abcdef")
        return "#" + String([r, g, b].flatMap { [digits[Int($0 >> 4)], digits[Int($0 & 0xf)]] })
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.singleValueContainer()
        let s = try c.decode(String.self)
        guard let rgb = Rgb(hex: s) else {
            throw DecodingError.dataCorruptedError(in: c, debugDescription: "bad colour \(s) (use #rrggbb)")
        }
        self = rgb
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.singleValueContainer()
        try c.encode(hex)
    }
}

/// The 20 base colour roles of a theme.
public struct Colors: Codable, Hashable, Sendable {
    public var background: Rgb
    public var surface: Rgb
    public var border: Rgb
    public var text: Rgb
    public var textMuted: Rgb
    public var accent: Rgb
    public var user: Rgb
    public var assistant: Rgb
    public var thinking: Rgb
    public var tool: Rgb
    public var success: Rgb
    public var warning: Rgb
    public var error: Rgb
    public var selection: Rgb
    public var code: Rgb
    public var diffAdd: Rgb
    public var diffDel: Rgb
    public var meterOk: Rgb
    public var meterWarn: Rgb
    public var meterCrit: Rgb

    public init(
        background: Rgb, surface: Rgb, border: Rgb, text: Rgb, textMuted: Rgb, accent: Rgb, user: Rgb, assistant: Rgb, thinking: Rgb, tool: Rgb, success: Rgb, warning: Rgb, error: Rgb, selection: Rgb, code: Rgb, diffAdd: Rgb, diffDel: Rgb, meterOk: Rgb, meterWarn: Rgb, meterCrit: Rgb
    ) {
        self.background = background
        self.surface = surface
        self.border = border
        self.text = text
        self.textMuted = textMuted
        self.accent = accent
        self.user = user
        self.assistant = assistant
        self.thinking = thinking
        self.tool = tool
        self.success = success
        self.warning = warning
        self.error = error
        self.selection = selection
        self.code = code
        self.diffAdd = diffAdd
        self.diffDel = diffDel
        self.meterOk = meterOk
        self.meterWarn = meterWarn
        self.meterCrit = meterCrit
    }

    enum CodingKeys: String, CodingKey {
        case background
        case surface
        case border
        case text
        case textMuted = "text_muted"
        case accent
        case user
        case assistant
        case thinking
        case tool
        case success
        case warning
        case error
        case selection
        case code
        case diffAdd = "diff_add"
        case diffDel = "diff_del"
        case meterOk = "meter_ok"
        case meterWarn = "meter_warn"
        case meterCrit = "meter_crit"
    }
}

/// A colour drawn at an opacity over whatever is below it.
public struct Layer: Codable, Hashable, Sendable {
    public var color: Rgb
    public var alpha: Double

    public init(color: Rgb, alpha: Double) {
        self.color = color
        self.alpha = alpha
    }
}

/// Every colour of a theme as the apps use it: the base roles, the opaque derived roles
/// and the layers (ui-spec.md, 3.2 and 3.3). The host sends it resolved, as JSON with the
/// token file's names; `builtin` holds the built-in themes.
public struct Palette: Codable, Hashable, Sendable {
    public var base: Colors
    public var sidebar: Rgb
    public var overlay: Rgb
    public var userBubble: Rgb
    public var borderSubtle: Rgb
    public var borderStrong: Rgb
    public var textStrong: Rgb
    public var textDisabled: Rgb
    public var accentHover: Rgb
    public var accentPressed: Rgb
    public var onAccent: Rgb
    public var onError: Rgb
    public var quiet: Rgb
    public var errorQuiet: Rgb
    public var warningQuiet: Rgb
    public var successQuiet: Rgb
    public var diffAddQuiet: Rgb
    public var diffDelQuiet: Rgb
    public var primary: Rgb
    public var onPrimary: Rgb
    public var raised: Rgb
    public var control: Rgb
    public var ink: Rgb
    public var hover: Layer
    public var pressed: Layer
    public var selected: Layer
    public var accentSoft: Layer
    public var successSoft: Layer
    public var warningSoft: Layer
    public var errorSoft: Layer
    public var diffAddBg: Layer
    public var diffDelBg: Layer
    public var diffAddWord: Layer
    public var diffDelWord: Layer
    public var noteBg: Layer
    public var scrim: Layer
    public var shadow: Layer
    public var highlight: Layer
    public var glow: Layer
    public var highContrast: Bool
    public var dark: Bool

    public init(
        base: Colors, sidebar: Rgb, overlay: Rgb, userBubble: Rgb, borderSubtle: Rgb, borderStrong: Rgb, textStrong: Rgb, textDisabled: Rgb, accentHover: Rgb, accentPressed: Rgb, onAccent: Rgb, onError: Rgb, quiet: Rgb, errorQuiet: Rgb, warningQuiet: Rgb, successQuiet: Rgb, diffAddQuiet: Rgb, diffDelQuiet: Rgb, primary: Rgb, onPrimary: Rgb, raised: Rgb, control: Rgb, ink: Rgb, hover: Layer, pressed: Layer, selected: Layer, accentSoft: Layer, successSoft: Layer, warningSoft: Layer, errorSoft: Layer, diffAddBg: Layer, diffDelBg: Layer, diffAddWord: Layer, diffDelWord: Layer, noteBg: Layer, scrim: Layer, shadow: Layer, highlight: Layer, glow: Layer, highContrast: Bool, dark: Bool
    ) {
        self.base = base
        self.sidebar = sidebar
        self.overlay = overlay
        self.userBubble = userBubble
        self.borderSubtle = borderSubtle
        self.borderStrong = borderStrong
        self.textStrong = textStrong
        self.textDisabled = textDisabled
        self.accentHover = accentHover
        self.accentPressed = accentPressed
        self.onAccent = onAccent
        self.onError = onError
        self.quiet = quiet
        self.errorQuiet = errorQuiet
        self.warningQuiet = warningQuiet
        self.successQuiet = successQuiet
        self.diffAddQuiet = diffAddQuiet
        self.diffDelQuiet = diffDelQuiet
        self.primary = primary
        self.onPrimary = onPrimary
        self.raised = raised
        self.control = control
        self.ink = ink
        self.hover = hover
        self.pressed = pressed
        self.selected = selected
        self.accentSoft = accentSoft
        self.successSoft = successSoft
        self.warningSoft = warningSoft
        self.errorSoft = errorSoft
        self.diffAddBg = diffAddBg
        self.diffDelBg = diffDelBg
        self.diffAddWord = diffAddWord
        self.diffDelWord = diffDelWord
        self.noteBg = noteBg
        self.scrim = scrim
        self.shadow = shadow
        self.highlight = highlight
        self.glow = glow
        self.highContrast = highContrast
        self.dark = dark
    }

    enum CodingKeys: String, CodingKey {
        case base
        case sidebar
        case overlay
        case userBubble = "user_bubble"
        case borderSubtle = "border_subtle"
        case borderStrong = "border_strong"
        case textStrong = "text_strong"
        case textDisabled = "text_disabled"
        case accentHover = "accent_hover"
        case accentPressed = "accent_pressed"
        case onAccent = "on_accent"
        case onError = "on_error"
        case quiet
        case errorQuiet = "error_quiet"
        case warningQuiet = "warning_quiet"
        case successQuiet = "success_quiet"
        case diffAddQuiet = "diff_add_quiet"
        case diffDelQuiet = "diff_del_quiet"
        case primary
        case onPrimary = "on_primary"
        case raised
        case control
        case ink
        case hover
        case pressed
        case selected
        case accentSoft = "accent_soft"
        case successSoft = "success_soft"
        case warningSoft = "warning_soft"
        case errorSoft = "error_soft"
        case diffAddBg = "diff_add_bg"
        case diffDelBg = "diff_del_bg"
        case diffAddWord = "diff_add_word"
        case diffDelWord = "diff_del_word"
        case noteBg = "note_bg"
        case scrim
        case shadow
        case highlight
        case glow
        case highContrast = "high_contrast"
        case dark
    }

    /// A colour by its role name in the token file (`text_muted`, `on_accent`), as
    /// `Tokens.status` and `Tokens.syntax` name them.
    public func color(_ role: String) -> Rgb? {
        switch role {
        case "background": return base.background
        case "surface": return base.surface
        case "border": return base.border
        case "text": return base.text
        case "text_muted": return base.textMuted
        case "accent": return base.accent
        case "user": return base.user
        case "assistant": return base.assistant
        case "thinking": return base.thinking
        case "tool": return base.tool
        case "success": return base.success
        case "warning": return base.warning
        case "error": return base.error
        case "selection": return base.selection
        case "code": return base.code
        case "diff_add": return base.diffAdd
        case "diff_del": return base.diffDel
        case "meter_ok": return base.meterOk
        case "meter_warn": return base.meterWarn
        case "meter_crit": return base.meterCrit
        case "sidebar": return sidebar
        case "overlay": return overlay
        case "user_bubble": return userBubble
        case "border_subtle": return borderSubtle
        case "border_strong": return borderStrong
        case "text_strong": return textStrong
        case "text_disabled": return textDisabled
        case "accent_hover": return accentHover
        case "accent_pressed": return accentPressed
        case "on_accent": return onAccent
        case "on_error": return onError
        case "quiet": return quiet
        case "error_quiet": return errorQuiet
        case "warning_quiet": return warningQuiet
        case "success_quiet": return successQuiet
        case "diff_add_quiet": return diffAddQuiet
        case "diff_del_quiet": return diffDelQuiet
        case "primary": return primary
        case "on_primary": return onPrimary
        case "raised": return raised
        case "control": return control
        case "ink": return ink
        default: return nil
        }
    }

    /// A layer by name (`hover`, `accent_soft`).
    public func layer(_ name: String) -> Layer? {
        switch name {
        case "hover": return hover
        case "pressed": return pressed
        case "selected": return selected
        case "accent_soft": return accentSoft
        case "success_soft": return successSoft
        case "warning_soft": return warningSoft
        case "error_soft": return errorSoft
        case "diff_add_bg": return diffAddBg
        case "diff_del_bg": return diffDelBg
        case "diff_add_word": return diffAddWord
        case "diff_del_word": return diffDelWord
        case "note_bg": return noteBg
        case "scrim": return scrim
        case "shadow": return shadow
        case "highlight": return highlight
        case "glow": return glow
        default: return nil
        }
    }

    /// The built-in themes, in the order Settings shows them.
    public static let builtinNames = ["low-dark", "low-light", "high-contrast", "mono"]

    /// The built-in themes, resolved.
    public static let builtin: [String: Palette] = [
        "low-dark": builtinLowDark,
        "low-light": builtinLowLight,
        "high-contrast": builtinHighContrast,
        "mono": builtinMono,
    ]

    private static let builtinLowDark = Palette(
        base: Colors(
            background: Rgb(0x12, 0x12, 0x18), surface: Rgb(0x1a, 0x1a, 0x24),
            border: Rgb(0x30, 0x30, 0x3f), text: Rgb(0xe4, 0xe4, 0xec),
            textMuted: Rgb(0x9c, 0x9c, 0xb0), accent: Rgb(0x8f, 0x9d, 0xff),
            user: Rgb(0xa9, 0xb4, 0xff), assistant: Rgb(0xe4, 0xe4, 0xec),
            thinking: Rgb(0x8d, 0x8d, 0xa1), tool: Rgb(0xa8, 0xa8, 0xbc),
            success: Rgb(0x7c, 0xc3, 0x9a), warning: Rgb(0xe6, 0xb4, 0x8c),
            error: Rgb(0xe5, 0x8f, 0x95), selection: Rgb(0x2a, 0x2d, 0x4a),
            code: Rgb(0xc3, 0xc6, 0xd8), diffAdd: Rgb(0x7c, 0xc3, 0x9a),
            diffDel: Rgb(0xe5, 0x8f, 0x95), meterOk: Rgb(0x8f, 0x9d, 0xff),
            meterWarn: Rgb(0xe6, 0xb4, 0x8c), meterCrit: Rgb(0xe5, 0x8f, 0x95)
        ),
        sidebar: Rgb(0x0e, 0x0e, 0x13),
        overlay: Rgb(0x26, 0x26, 0x30),
        userBubble: Rgb(0x2b, 0x2c, 0x3e),
        borderSubtle: Rgb(0x21, 0x21, 0x2c),
        borderStrong: Rgb(0x6a, 0x6a, 0x76),
        textStrong: Rgb(0xf4, 0xf4, 0xf7),
        textDisabled: Rgb(0x5e, 0x5e, 0x6c),
        accentHover: Rgb(0x9f, 0xab, 0xff),
        accentPressed: Rgb(0x7b, 0x87, 0xdb),
        onAccent: Rgb(0x14, 0x16, 0x24),
        onError: Rgb(0x20, 0x14, 0x15),
        quiet: Rgb(0x85, 0x85, 0x96),
        errorQuiet: Rgb(0xc1, 0x96, 0xa3),
        warningQuiet: Rgb(0xc1, 0xa8, 0x9e),
        successQuiet: Rgb(0x8c, 0xb0, 0xa5),
        diffAddQuiet: Rgb(0x8a, 0xb1, 0xa4),
        diffDelQuiet: Rgb(0xc4, 0x95, 0xa1),
        primary: Rgb(0xf4, 0xf4, 0xf7),
        onPrimary: Rgb(0x12, 0x12, 0x18),
        raised: Rgb(0x20, 0x20, 0x2a),
        control: Rgb(0x28, 0x28, 0x32),
        ink: Rgb(0x86, 0x86, 0x8d),
        hover: Layer(color: Rgb(0xe4, 0xe4, 0xec), alpha: 0.06),
        pressed: Layer(color: Rgb(0xe4, 0xe4, 0xec), alpha: 0.1),
        selected: Layer(color: Rgb(0xe4, 0xe4, 0xec), alpha: 0.09),
        accentSoft: Layer(color: Rgb(0x8f, 0x9d, 0xff), alpha: 0.16),
        successSoft: Layer(color: Rgb(0x7c, 0xc3, 0x9a), alpha: 0.16),
        warningSoft: Layer(color: Rgb(0xe6, 0xb4, 0x8c), alpha: 0.1),
        errorSoft: Layer(color: Rgb(0xe5, 0x8f, 0x95), alpha: 0.1),
        diffAddBg: Layer(color: Rgb(0x7c, 0xc3, 0x9a), alpha: 0.1),
        diffDelBg: Layer(color: Rgb(0xe5, 0x8f, 0x95), alpha: 0.1),
        diffAddWord: Layer(color: Rgb(0x7c, 0xc3, 0x9a), alpha: 0.26),
        diffDelWord: Layer(color: Rgb(0xe5, 0x8f, 0x95), alpha: 0.26),
        noteBg: Layer(color: Rgb(0x8f, 0x9d, 0xff), alpha: 0.1),
        scrim: Layer(color: Rgb(0x00, 0x00, 0x00), alpha: 0.5),
        shadow: Layer(color: Rgb(0x00, 0x00, 0x00), alpha: 0.45),
        highlight: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0.05),
        glow: Layer(color: Rgb(0x8f, 0x9d, 0xff), alpha: 0.24),
        highContrast: false,
        dark: true
    )

    private static let builtinLowLight = Palette(
        base: Colors(
            background: Rgb(0xff, 0xff, 0xff), surface: Rgb(0xf4, 0xf4, 0xf7),
            border: Rgb(0xd9, 0xd9, 0xe2), text: Rgb(0x15, 0x15, 0x1f),
            textMuted: Rgb(0x5c, 0x5c, 0x70), accent: Rgb(0x33, 0x40, 0xc2),
            user: Rgb(0x33, 0x40, 0xc2), assistant: Rgb(0x15, 0x15, 0x1f),
            thinking: Rgb(0x6a, 0x6a, 0x7e), tool: Rgb(0x55, 0x55, 0x6a),
            success: Rgb(0x1f, 0x7a, 0x4a), warning: Rgb(0x8a, 0x58, 0x26),
            error: Rgb(0xb8, 0x3a, 0x44), selection: Rgb(0xdf, 0xe3, 0xff),
            code: Rgb(0x33, 0x38, 0x4d), diffAdd: Rgb(0x1f, 0x7a, 0x4a),
            diffDel: Rgb(0xb8, 0x3a, 0x44), meterOk: Rgb(0x33, 0x40, 0xc2),
            meterWarn: Rgb(0x8a, 0x58, 0x26), meterCrit: Rgb(0xb8, 0x3a, 0x44)
        ),
        sidebar: Rgb(0xf6, 0xf6, 0xf6),
        overlay: Rgb(0xff, 0xff, 0xff),
        userBubble: Rgb(0xe1, 0xe2, 0xf2),
        borderSubtle: Rgb(0xec, 0xec, 0xf1),
        borderStrong: Rgb(0x85, 0x85, 0x8e),
        textStrong: Rgb(0x08, 0x08, 0x0c),
        textDisabled: Rgb(0xa5, 0xa5, 0xb0),
        accentHover: Rgb(0x2c, 0x37, 0xa7),
        accentPressed: Rgb(0x26, 0x2f, 0x90),
        onAccent: Rgb(0xff, 0xff, 0xff),
        onError: Rgb(0xff, 0xff, 0xff),
        quiet: Rgb(0x6c, 0x6c, 0x7e),
        errorQuiet: Rgb(0x8a, 0x4b, 0x5a),
        warningQuiet: Rgb(0x73, 0x5a, 0x4b),
        successQuiet: Rgb(0x3e, 0x6b, 0x5d),
        diffAddQuiet: Rgb(0x3a, 0x6d, 0x5b),
        diffDelQuiet: Rgb(0x8f, 0x49, 0x58),
        primary: Rgb(0x08, 0x08, 0x0c),
        onPrimary: Rgb(0xff, 0xff, 0xff),
        raised: Rgb(0xff, 0xff, 0xff),
        control: Rgb(0xe4, 0xe4, 0xe8),
        ink: Rgb(0x7e, 0x7e, 0x84),
        hover: Layer(color: Rgb(0x15, 0x15, 0x1f), alpha: 0.05),
        pressed: Layer(color: Rgb(0x15, 0x15, 0x1f), alpha: 0.09),
        selected: Layer(color: Rgb(0x15, 0x15, 0x1f), alpha: 0.07),
        accentSoft: Layer(color: Rgb(0x33, 0x40, 0xc2), alpha: 0.12),
        successSoft: Layer(color: Rgb(0x1f, 0x7a, 0x4a), alpha: 0.12),
        warningSoft: Layer(color: Rgb(0x8a, 0x58, 0x26), alpha: 0.07),
        errorSoft: Layer(color: Rgb(0xb8, 0x3a, 0x44), alpha: 0.07),
        diffAddBg: Layer(color: Rgb(0x2f, 0xb8, 0x6e), alpha: 0.16),
        diffDelBg: Layer(color: Rgb(0xb8, 0x3a, 0x44), alpha: 0.09),
        diffAddWord: Layer(color: Rgb(0x1f, 0x7a, 0x4a), alpha: 0.22),
        diffDelWord: Layer(color: Rgb(0xb8, 0x3a, 0x44), alpha: 0.2),
        noteBg: Layer(color: Rgb(0x33, 0x40, 0xc2), alpha: 0.07),
        scrim: Layer(color: Rgb(0x00, 0x00, 0x00), alpha: 0.3),
        shadow: Layer(color: Rgb(0x00, 0x00, 0x00), alpha: 0.18),
        highlight: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0.6),
        glow: Layer(color: Rgb(0x33, 0x40, 0xc2), alpha: 0.24),
        highContrast: false,
        dark: false
    )

    private static let builtinHighContrast = Palette(
        base: Colors(
            background: Rgb(0x00, 0x00, 0x00), surface: Rgb(0x10, 0x10, 0x10),
            border: Rgb(0xff, 0xff, 0xff), text: Rgb(0xff, 0xff, 0xff),
            textMuted: Rgb(0xd2, 0xd2, 0xd2), accent: Rgb(0x00, 0xe5, 0xff),
            user: Rgb(0xa9, 0xb4, 0xff), assistant: Rgb(0xff, 0xff, 0xff),
            thinking: Rgb(0xbd, 0xbd, 0xbd), tool: Rgb(0xd4, 0xc6, 0xff),
            success: Rgb(0x00, 0xff, 0x6a), warning: Rgb(0xff, 0xb8, 0x66),
            error: Rgb(0xff, 0x90, 0x90), selection: Rgb(0x30, 0x30, 0x60),
            code: Rgb(0xe0, 0xe0, 0xff), diffAdd: Rgb(0x00, 0xff, 0x6a),
            diffDel: Rgb(0xff, 0x90, 0x90), meterOk: Rgb(0x00, 0xe5, 0xff),
            meterWarn: Rgb(0xff, 0xb8, 0x66), meterCrit: Rgb(0xff, 0x90, 0x90)
        ),
        sidebar: Rgb(0x00, 0x00, 0x00),
        overlay: Rgb(0x1e, 0x1e, 0x1e),
        userBubble: Rgb(0x22, 0x24, 0x2d),
        borderSubtle: Rgb(0xff, 0xff, 0xff),
        borderStrong: Rgb(0xff, 0xff, 0xff),
        textStrong: Rgb(0xff, 0xff, 0xff),
        textDisabled: Rgb(0x93, 0x93, 0x93),
        accentHover: Rgb(0x24, 0xe9, 0xff),
        accentPressed: Rgb(0x00, 0xc5, 0xdb),
        onAccent: Rgb(0x00, 0x20, 0x24),
        onError: Rgb(0x24, 0x14, 0x14),
        quiet: Rgb(0xd2, 0xd2, 0xd2),
        errorQuiet: Rgb(0xff, 0x90, 0x90),
        warningQuiet: Rgb(0xff, 0xb8, 0x66),
        successQuiet: Rgb(0x00, 0xff, 0x6a),
        diffAddQuiet: Rgb(0x00, 0xff, 0x6a),
        diffDelQuiet: Rgb(0xff, 0x90, 0x90),
        primary: Rgb(0xff, 0xff, 0xff),
        onPrimary: Rgb(0x00, 0x00, 0x00),
        raised: Rgb(0x10, 0x10, 0x10),
        control: Rgb(0x21, 0x21, 0x21),
        ink: Rgb(0x8c, 0x8c, 0x8c),
        hover: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0.12),
        pressed: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0.2),
        selected: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0.16),
        accentSoft: Layer(color: Rgb(0x00, 0xe5, 0xff), alpha: 0.24),
        successSoft: Layer(color: Rgb(0x00, 0xff, 0x6a), alpha: 0.24),
        warningSoft: Layer(color: Rgb(0xff, 0xb8, 0x66), alpha: 0.24),
        errorSoft: Layer(color: Rgb(0xff, 0x90, 0x90), alpha: 0.24),
        diffAddBg: Layer(color: Rgb(0x00, 0xff, 0x6a), alpha: 0.24),
        diffDelBg: Layer(color: Rgb(0xff, 0x90, 0x90), alpha: 0.24),
        diffAddWord: Layer(color: Rgb(0x00, 0xff, 0x6a), alpha: 0.45),
        diffDelWord: Layer(color: Rgb(0xff, 0x90, 0x90), alpha: 0.45),
        noteBg: Layer(color: Rgb(0x00, 0xe5, 0xff), alpha: 0.24),
        scrim: Layer(color: Rgb(0x00, 0x00, 0x00), alpha: 0.6),
        shadow: Layer(color: Rgb(0x00, 0x00, 0x00), alpha: 0),
        highlight: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0),
        glow: Layer(color: Rgb(0x00, 0xe5, 0xff), alpha: 0.4),
        highContrast: true,
        dark: true
    )

    private static let builtinMono = Palette(
        base: Colors(
            background: Rgb(0x00, 0x00, 0x00), surface: Rgb(0x11, 0x11, 0x11),
            border: Rgb(0x80, 0x80, 0x80), text: Rgb(0xff, 0xff, 0xff),
            textMuted: Rgb(0xa0, 0xa0, 0xa0), accent: Rgb(0xff, 0xff, 0xff),
            user: Rgb(0xff, 0xff, 0xff), assistant: Rgb(0xff, 0xff, 0xff),
            thinking: Rgb(0xa0, 0xa0, 0xa0), tool: Rgb(0xff, 0xff, 0xff),
            success: Rgb(0xff, 0xff, 0xff), warning: Rgb(0xff, 0xff, 0xff),
            error: Rgb(0xff, 0xff, 0xff), selection: Rgb(0x40, 0x40, 0x40),
            code: Rgb(0xff, 0xff, 0xff), diffAdd: Rgb(0xff, 0xff, 0xff),
            diffDel: Rgb(0xa0, 0xa0, 0xa0), meterOk: Rgb(0xff, 0xff, 0xff),
            meterWarn: Rgb(0xff, 0xff, 0xff), meterCrit: Rgb(0xff, 0xff, 0xff)
        ),
        sidebar: Rgb(0x00, 0x00, 0x00),
        overlay: Rgb(0x1f, 0x1f, 0x1f),
        userBubble: Rgb(0x2e, 0x2e, 0x2e),
        borderSubtle: Rgb(0x40, 0x40, 0x40),
        borderStrong: Rgb(0xa9, 0xa9, 0xa9),
        textStrong: Rgb(0xff, 0xff, 0xff),
        textDisabled: Rgb(0x58, 0x58, 0x58),
        accentHover: Rgb(0xff, 0xff, 0xff),
        accentPressed: Rgb(0xdb, 0xdb, 0xdb),
        onAccent: Rgb(0x24, 0x24, 0x24),
        onError: Rgb(0x24, 0x24, 0x24),
        quiet: Rgb(0x85, 0x85, 0x85),
        errorQuiet: Rgb(0xd0, 0xd0, 0xd0),
        warningQuiet: Rgb(0xd0, 0xd0, 0xd0),
        successQuiet: Rgb(0xd0, 0xd0, 0xd0),
        diffAddQuiet: Rgb(0xd4, 0xd4, 0xd4),
        diffDelQuiet: Rgb(0xa0, 0xa0, 0xa0),
        primary: Rgb(0xff, 0xff, 0xff),
        onPrimary: Rgb(0x00, 0x00, 0x00),
        raised: Rgb(0x18, 0x18, 0x18),
        control: Rgb(0x22, 0x22, 0x22),
        ink: Rgb(0x8c, 0x8c, 0x8c),
        hover: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0.06),
        pressed: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0.1),
        selected: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0.09),
        accentSoft: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0.16),
        successSoft: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0.16),
        warningSoft: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0.1),
        errorSoft: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0.1),
        diffAddBg: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0.1),
        diffDelBg: Layer(color: Rgb(0xa0, 0xa0, 0xa0), alpha: 0.1),
        diffAddWord: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0.26),
        diffDelWord: Layer(color: Rgb(0xa0, 0xa0, 0xa0), alpha: 0.26),
        noteBg: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0.1),
        scrim: Layer(color: Rgb(0x00, 0x00, 0x00), alpha: 0.5),
        shadow: Layer(color: Rgb(0x00, 0x00, 0x00), alpha: 0.45),
        highlight: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0.05),
        glow: Layer(color: Rgb(0xff, 0xff, 0xff), alpha: 0.24),
        highContrast: false,
        dark: true
    )
}
