import AppKit
import LowProtocol
import SwiftUI
import Testing

@testable import LowModels
@testable import LowUI

@MainActor
@Suite("Rows, disclosures, shells, toasts, banners, skeletons, empty states")
struct ComponentsSurfacesTests {
    @Test("rows take the hover, pressed and selected layers; high contrast outlines selected")
    func rowLook() {
        #expect(
            RowLook.appearance(state: .normal, highContrast: false) == Appearance(foreground: .text)
        )
        #expect(RowLook.appearance(state: .hovered, highContrast: false).layers == [.hover])
        #expect(RowLook.appearance(state: .pressed, highContrast: false).layers == [.pressed])
        #expect(
            RowLook.appearance(state: .selected, highContrast: false)
                == Appearance(layers: [.selected], foreground: .text))
        #expect(
            RowLook.appearance(state: .selected, highContrast: true)
                == Appearance(layers: [.selected], outline: .border, foreground: .text))
        let both = ControlState(isHovered: true, isSelected: true)
        #expect(RowLook.appearance(state: both, highContrast: false).layers == [.selected, .hover])
    }

    @Test("session rows are session_row high: two lines, or one in compact density")
    func sessionRows() throws {
        #expect(SessionListRow.titleStyle(isSelected: false, isUnread: false) == (.ui, .text))
        #expect(
            SessionListRow.titleStyle(isSelected: true, isUnread: false) == (.uiMedium, .textStrong)
        )
        #expect(
            SessionListRow.titleStyle(isSelected: false, isUnread: true) == (.uiStrong, .textStrong)
        )
        for look in sampleLooks {
            let row = SessionListRow(
                title: "Fix flaky parser test", state: .needsApproval,
                line2: "Needs approval · edit tests/parser.rs", time: "now", project: "api-server"
            ) {}
            .frame(width: 248)
            #expect(try #require(renderedSize(row, look)).height == look.size.sessionRow)
            let project = ProjectListRow(name: "api-server", isOpen: .constant(true), sessions: 4) {
            }
            .frame(width: 248)
            #expect(try #require(renderedSize(project, look)).height == look.size.projectRow)
            let more = ShowMoreRow(count: 7) {}.frame(width: 248)
            #expect(try #require(renderedSize(more, look)).height == look.size.row)
            let nav = NavRow(A11y.settings, icon: .settings) {}.frame(width: 220)
            #expect(try #require(renderedSize(nav, look)).height == look.size.row)
            let file = FileRow(
                path: "src/lexer.rs", change: .changed, added: 18, removed: 4, onRevert: {},
                action: {}
            )
            .frame(width: 340)
            #expect(try #require(renderedSize(file, look)).height == look.scaled(32))
        }
        #expect(ProjectListRow.newSessionName("api-server") == "New session in api-server")
        #expect(ShowMoreRow.label(7) == "Show 7 more")
    }

    @Test("navigation rows: text_muted, text when hovered, text_strong when selected")
    func navRows() {
        #expect(NavRow.foreground(state: .normal) == .textMuted)
        #expect(NavRow.foreground(state: .hovered) == .text)
        #expect(NavRow.foreground(state: .selected) == .textStrong)
        #expect(NavRow.foreground(state: .disabled) == .textDisabled)
    }

    @Test("file rows split the path and show the counts that are not zero")
    func fileRows() {
        #expect(FileRow.split("src/lexer.rs") == ("src/", "lexer.rs"))
        #expect(FileRow.split("README.md") == ("", "README.md"))
        #expect(FileRow.counts(added: 18, removed: 4).map(\.0) == ["+18", "\u{2212}4"])
        #expect(FileRow.counts(added: 24, removed: 0).map(\.0) == ["+24"])
        #expect(FileRow.counts(added: 0, removed: 3).map(\.0) == ["\u{2212}3"])
        #expect(FileRow.counts(added: 0, removed: 0).map(\.0) == ["+0"])
        #expect(FileRow.counts(added: 1, removed: 1).map(\.1) == [.diffAdd, .diffDel])
        // At rest and in the trace the counts are quiet (1.2).
        #expect(
            FileRow.counts(added: 1, removed: 1, quiet: true).map(\.1)
                == [.diffAddQuiet, .diffDelQuiet])
        #expect(FileChange.changed.mark == "~" && FileChange.created.mark == "+")
    }

    @Test("settings rows are at least settings_row high (40 [32]), list rows at least 40")
    func formRows() throws {
        for look in sampleLooks {
            let settings = SettingsRow("Default model") { Text("x") }.frame(width: 400)
            #expect(try #require(renderedSize(settings, look)).height == look.size.settingsRow)
            let toggle = SettingsToggleRow("Low-memory mode", isOn: .constant(true)).frame(
                width: 400)
            // In compact density the switch and the padding make it 34.
            let h = try #require(renderedSize(toggle, look)).height
            #expect(h >= look.size.settingsRow && h < look.scaled(48))
            let list = ListRow { Text("Anthropic") }.frame(width: 400)
            #expect(try #require(renderedSize(list, look)).height == look.scaled(40))
        }
    }

    @Test("disclosures turn their chevron; what opens reveals from its top edge (1.7 #4)")
    func disclosure() throws {
        #expect(Disclosure<EmptyView, EmptyView>.chevronAngle(isExpanded: false) == 0)
        #expect(Disclosure<EmptyView, EmptyView>.chevronAngle(isExpanded: true) == 90)
        // A block of colour 40 high, revealed to a fraction: rows drawn from the top.
        func drawnRows(_ progress: CGFloat) throws -> Int {
            let view = Color.red.frame(width: 20, height: 40)
                .modifier(Reveal(progress: progress))
                .background(Color.white)
            let renderer = ImageRenderer(content: view)
            renderer.scale = 1
            let image = try #require(renderer.cgImage)
            let rep = NSBitmapImageRep(cgImage: image)
            return (0..<rep.pixelsHigh).filter { y in
                guard let c = rep.colorAt(x: 10, y: y)?.usingColorSpace(.sRGB) else { return false }
                // Red at any opacity over white: green drops.
                return c.greenComponent < 0.9
            }.count
        }
        #expect(try drawnRows(0) == 0)
        #expect(try drawnRows(1) == 40)
        let half = try drawnRows(0.5)
        #expect((18...22).contains(half), "\(half)")
    }

    @Test("toasts: kinds, three at most with the newest lowest, errors stay")
    func toasts() throws {
        #expect(ToastKind.info.icon == (.info, .textMuted))
        #expect(ToastKind.success.icon == (.check, .success))
        #expect(ToastKind.warning.icon == (.alert, .warning))
        #expect(ToastKind.error.icon == (.error, .error))
        #expect(ToastKind.error.staysUntilClosed && !ToastKind.info.staysUntilClosed)
        #expect(ToastKind(Level.warn) == .warning)
        #expect(ToastKind(Level.error) == .error)
        #expect(ToastKind(Level.info) == .info)
        #expect(ToastStack.shown([1, 2, 3, 4]) == [2, 3, 4])
        #expect(ToastStack.shown([1, 2]) == [1, 2])
        let content = ToastContent(Toast(id: 7, level: .error, text: "The engine stopped."))
        #expect(content.id == 7 && content.title == "The engine stopped." && content.kind == .error)
        let size = try #require(
            renderedSize(
                ToastView(ToastContent(id: 1, title: "Added api-server"), onClose: {}), Look()))
        #expect(size.width == Tokens.Layout.toastW)
    }

    @Test("banners: an error outranks a warning, which outranks a neutral banner")
    func banners() throws {
        #expect(Banner.shown([]) == nil)
        #expect(Banner.shown([.neutral, .warning, .neutral]) == 1)
        #expect(Banner.shown([.warning, .error, .neutral]) == 1)
        #expect(Banner.shown([.neutral, .neutral]) == 0)
        #expect(Banner.shown([.warning, .warning]) == 0)
        #expect(BannerKind.neutral.fill == (.surface, nil))
        #expect(BannerKind.warning.fill == (.background, .warningSoft))
        #expect(BannerKind.error.fill == (.background, .errorSoft))
        #expect(BannerKind.warning.icon == (.alert, .warning))
        for look in sampleLooks {
            let banner = Banner("No model is set up.").frame(width: 600)
            #expect(try #require(renderedSize(banner, look)).height >= look.scaled(36))
        }
    }

    @Test("skeletons: 60, 85 and 40 % lines after 150 ms; Loading in low-memory mode")
    func skeleton() throws {
        #expect(Skeleton.widths == [0.6, 0.85, 0.4])
        #expect(Skeleton.delay == .milliseconds(150))
        #expect(Skeleton.word == "Loading")
        let size = try #require(
            renderedSize(Skeleton(lines: 3, delayed: false).frame(width: 200), Look()))
        #expect(size.height == 3 * Look().size.bodyLine)
    }

    @Test("floating surfaces cast their shadow outside their edge; high contrast casts none")
    func shadows() throws {
        func belowAndCorner(_ look: Look) throws -> (below: [UInt8], corner: [UInt8]) {
            let surface = TooltipView("Sidebar", keycap: .action(.sidebar))
            let size = try #require(renderedSize(surface, look))
            let renderer = ImageRenderer(
                content: surface.padding(24).background(look.color(.background)).look(look))
            renderer.scale = 1
            let rep = NSBitmapImageRep(cgImage: try #require(renderer.cgImage))
            func pixel(_ x: Int, _ y: Int) -> [UInt8] {
                var samples = [Int](repeating: 0, count: max(4, rep.samplesPerPixel))
                rep.getPixel(&samples, atX: x, y: y)
                return samples.prefix(3).map { UInt8(clamping: $0) }
            }
            // 4 below the surface's bottom edge, under its middle: where the shadow falls.
            let below = pixel(24 + Int(size.width) / 2, 24 + Int(size.height) + 4)
            return (below, pixel(1, 1))
        }
        let dark = try belowAndCorner(Look())
        #expect(dark.corner == [0x12, 0x12, 0x18])
        #expect(dark.below.reduce(0) { $0 + Int($1) } < dark.corner.reduce(0) { $0 + Int($1) })
        let contrast = try belowAndCorner(Look(palette: .highContrast))
        #expect(contrast.below == contrast.corner)
        let lowMemory = try belowAndCorner(Look(lowMemory: true))
        #expect(lowMemory.below == lowMemory.corner)
    }

    @Test("a progress bar's fill is the rounded fraction of its width")
    func progressFill() throws {
        let look = Look()
        let renderer = ImageRenderer(
            content: ProgressBar("x", value: 0.5).frame(width: 100).look(look))
        renderer.scale = 1
        let rep = NSBitmapImageRep(cgImage: try #require(renderer.cgImage))
        func pixel(_ x: Int) -> [UInt8] {
            var samples = [Int](repeating: 0, count: max(4, rep.samplesPerPixel))
            rep.getPixel(&samples, atX: x, y: 2)
            return samples.prefix(3).map { UInt8(clamping: $0) }
        }
        let accent = look.palette.base.accent
        let border = look.palette.base.border
        #expect(pixel(25) == [accent.r, accent.g, accent.b])
        #expect(pixel(48) == [accent.r, accent.g, accent.b])
        #expect(pixel(52) == [border.r, border.g, border.b])
        #expect(pixel(75) == [border.r, border.g, border.b])
    }

    @Test("shells: dialogs 440, popovers 320, tooltips at most 280, empty-state text 360")
    func shells() throws {
        let dialog = try #require(
            renderedSize(
                DialogShell("Revert all files?") {
                    EmptyView()
                } actions: {
                    EmptyView()
                }, Look()))
        #expect(dialog.width == Tokens.Layout.dialogW)
        let popover = try #require(renderedSize(PopoverShell { Text("x") }, Look()))
        #expect(popover.width == Tokens.Layout.popoverW)
        let tooltip = try #require(
            renderedSize(TooltipView(String(repeating: "A long tooltip ", count: 10)), Look()))
        #expect(tooltip.width <= Tokens.Layout.tooltipMaxW)
        #expect(EmptyState.textWidth == 360)
    }

    /// Design pass, bug 9: a control reads its own focus (`OwnFocus`), never the focus of a
    /// focusable ancestor such as the approval card, so a focused card does not ring every
    /// button in it. Bug 10: a keycap on a filled button is its text colour at 70 % on an
    /// outline of it at 25 %.
    @Test("a focused card does not light its buttons, and a keycap on a fill reads")
    func aFocusedCardDoesNotLightItsButtons() {
        typealias I = Interactive<EmptyView>
        #expect(!I.showsFocus(own: false, forced: false, enabled: true))
        #expect(I.showsFocus(own: true, forced: false, enabled: true))
        #expect(I.showsFocus(own: false, forced: true, enabled: true))
        #expect(!I.showsFocus(own: true, forced: false, enabled: false))
        #expect(EnvironmentValues().controlFocused == false)
        #expect(Keycap.onFillText == 0.7 && Keycap.onFillOutline == 0.25)
        #expect(EnvironmentValues().keycapOnFill == nil)
        let button = LowButton("Allow once", variant: .primary, keycap: .allowOnce) {}
        #expect(ImageRenderer(content: button.environment(\.look, Look())).nsImage != nil)
    }
}
