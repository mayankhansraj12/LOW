import AppKit
import SwiftUI
import Testing

@testable import LowUI

/// The size of a view as SwiftUI lays it out on its own, at a scale of 1.
@MainActor
func renderedSize(_ view: some View, _ look: Look) -> CGSize? {
    let renderer = ImageRenderer(content: view.look(look))
    renderer.scale = 1
    guard let cg = renderer.cgImage else { return nil }
    return CGSize(width: cg.width, height: cg.height)
}

/// Both densities at 100 %, and comfortable at 150 %.
let sampleLooks = [Look(), Look(density: .compact), Look(textScale: 1.5)]

@MainActor
@Suite("Buttons, icon buttons, pickers, chips")
struct ComponentsControlsTests {
    @Test("buttons are painted as the table of 5.2 says")
    func buttonTable() {
        typealias A = Appearance
        let hover = ControlState.hovered
        let pressed = ControlState.pressed
        let off = ControlState.disabled
        let cases: [(ButtonVariant, ControlState, A)] = [
            (.secondary, .normal, A(fill: .control, foreground: .text)),
            (.secondary, hover, A(fill: .control, layers: [.hover], foreground: .text)),
            (.secondary, pressed, A(fill: .control, layers: [.pressed], foreground: .text)),
            (.secondary, off, A(fill: .control, foreground: .textDisabled, fillOpacity: 0.5)),
            (.primary, .normal, A(fill: .primary, foreground: .onPrimary, weight: .semibold)),
            (
                .primary, hover,
                A(fill: .primary, layers: [.hover], foreground: .onPrimary, weight: .semibold)
            ),
            (
                .primary, pressed,
                A(fill: .primary, layers: [.pressed], foreground: .onPrimary, weight: .semibold)
            ),
            (
                .primary, off,
                A(
                    fill: .surface, outline: .borderSubtle, foreground: .textDisabled,
                    weight: .semibold)
            ),
            (.ghost, .normal, A(foreground: .text)),
            (.ghost, hover, A(layers: [.hover], foreground: .text)),
            (.ghost, pressed, A(layers: [.pressed], foreground: .text)),
            (.ghost, off, A(foreground: .textDisabled)),
            (.danger, .normal, A(foreground: .error)),
            (.danger, hover, A(layers: [.errorSoft], foreground: .error)),
            (.danger, pressed, A(layers: [.errorSoft, .pressed], foreground: .error)),
            (.danger, off, A(foreground: .textDisabled)),
            (.dangerSolid, .normal, A(fill: .error, foreground: .onError, weight: .semibold)),
            (
                .dangerSolid, hover,
                A(fill: .error, layers: [.hover], foreground: .onError, weight: .semibold)
            ),
            (
                .dangerSolid, pressed,
                A(fill: .error, layers: [.pressed], foreground: .onError, weight: .semibold)
            ),
            (
                .dangerSolid, off,
                A(
                    fill: .surface, outline: .borderSubtle, foreground: .textDisabled,
                    weight: .semibold)
            ),
        ]
        for (variant, state, expected) in cases {
            #expect(LowButton.appearance(variant, state: state) == expected, "\(variant) \(state)")
        }
        // Loading: text in `text_muted`.
        for variant in ButtonVariant.allCases {
            #expect(LowButton.appearance(variant, state: .loading).foreground == .textMuted)
        }
        // The soft secondary has no outline but in the high-contrast profile (5.2).
        #expect(
            LowButton.appearance(.secondary, state: .normal, highContrast: true)
                == A(fill: .control, outline: .borderStrong, foreground: .text))
        #expect(
            LowButton.appearance(.secondary, state: .disabled, highContrast: true).outline
                == .borderSubtle)
    }

    @Test("buttons are 24, control and control_lg high, from the look")
    func buttonHeights() throws {
        for look in sampleLooks {
            #expect(LowButton.height(.small, look: look) == look.scaled(24))
            #expect(LowButton.height(.medium, look: look) == look.size.control)
            #expect(LowButton.height(.large, look: look) == look.size.controlLg)
            for size in ButtonSize.allCases {
                let rendered = try #require(renderedSize(LowButton("Label", size: size) {}, look))
                #expect(rendered.height == LowButton.height(size, look: look), "\(size)")
            }
            let withKeycap = try #require(
                renderedSize(
                    LowButton("Allow once", variant: .primary, keycap: .allowOnce) {}, look))
            #expect(withKeycap.height == look.size.control)
        }
    }

    @Test("a button with its own label has the same chrome and height")
    func ownLabel() throws {
        for look in sampleLooks {
            for size in ButtonSize.allCases {
                let button = Button {
                } label: {
                    HStack {
                        Keycap("1")
                        Text("cargo test")
                    }
                }
                .lowButtonStyle(.secondary, size: size)
                let rendered = try #require(renderedSize(button, look))
                #expect(rendered.height == LowButton.height(size, look: look), "\(size)")
            }
        }
    }

    @Test("a loading button keeps its width")
    func loadingWidth() throws {
        let look = Look()
        for (icon, keycap) in [(Icon?.none, KeyAction?.none), (.download, nil), (nil, .allowOnce)] {
            let rest = try #require(
                renderedSize(LowButton("Allow once", icon: icon, keycap: keycap) {}, look))
            let loading = try #require(
                renderedSize(
                    LowButton("Allow once", icon: icon, keycap: keycap, isLoading: true) {}, look))
            #expect(rest == loading)
        }
    }

    @Test("icon buttons follow 5.3: a square of control, 24 when small")
    func iconButtons() throws {
        #expect(
            IconButton.appearance(state: .normal, isOn: false) == Appearance(foreground: .textMuted)
        )
        #expect(
            IconButton.appearance(state: .hovered, isOn: false)
                == Appearance(layers: [.hover], foreground: .text))
        #expect(
            IconButton.appearance(state: .pressed, isOn: false)
                == Appearance(layers: [.selected], foreground: .text))
        #expect(
            IconButton.appearance(state: .normal, isOn: true)
                == Appearance(layers: [.selected], foreground: .text))
        #expect(
            IconButton.appearance(state: .disabled, isOn: true)
                == Appearance(foreground: .textDisabled))
        for look in sampleLooks {
            #expect(IconButton.side(.regular, look: look) == look.size.control)
            #expect(IconButton.side(.small, look: look) == look.scaled(24))
            let regular = try #require(renderedSize(IconButton(.sidebar, name: "Sidebar") {}, look))
            #expect(regular == CGSize(width: look.size.control, height: look.size.control))
            let small = try #require(
                renderedSize(IconButton(.copy, name: "Copy", size: .small) {}, look))
            #expect(small.height == look.scaled(24))
        }
        #expect(
            IconButton.tooltip("Sidebar", shortcut: KeyAction.sidebar.defaultChord)
                == "Sidebar (⌘B)")
        #expect(IconButton.tooltip("Copy message", shortcut: nil) == "Copy message")
    }

    @Test("a session row's tooltip names the model the row no longer shows (4.3)")
    func sessionRowTooltip() {
        #expect(
            SessionListRow.tooltip(
                title: "Fix it", line2: "2 turns", model: "granite", compact: false)
                == "Fix it\ngranite")
        #expect(
            SessionListRow.tooltip(title: "", line2: "2 turns", model: "granite", compact: true)
                == "New session\n2 turns\ngranite")
        #expect(
            SessionListRow.tooltip(title: "Fix it", line2: "2 turns", model: "", compact: false)
                == "Fix it")
    }

    @Test("pickers follow 5.5: inline at most 220 wide, outlined 220, field as wide as offered")
    func pickers() throws {
        #expect(
            LowPicker.appearance(.inline, tone: .normal, state: .normal)
                == Appearance(foreground: .text))
        #expect(
            LowPicker.appearance(.inline, tone: .accent, state: .hovered)
                == Appearance(layers: [.hover], foreground: .accent))
        #expect(
            LowPicker.appearance(.outlined, tone: .normal, state: .normal)
                == Appearance(fill: .surface, outline: .border, foreground: .text))
        #expect(
            LowPicker.appearance(.outlined, tone: .normal, state: .hovered).outline
                == .borderStrong)
        #expect(
            LowPicker.appearance(.inline, tone: .error, state: .disabled).foreground
                == .textDisabled)
        for look in sampleLooks {
            let short = try #require(renderedSize(LowPicker("Ask", name: "Mode", menu: []), look))
            #expect(short.height == look.size.control)
            #expect(short.width < 220)
            let long = try #require(
                renderedSize(
                    LowPicker(String(repeating: "bonsai ", count: 20), name: "Model", menu: []),
                    look))
            #expect(long.width == 220)
            let outlined = try #require(
                renderedSize(LowPicker("x", name: "Model", kind: .outlined, menu: []), look))
            #expect(outlined == CGSize(width: 220, height: look.size.control))
            let field = try #require(
                renderedSize(
                    LowPicker("x", name: "Model", kind: .field, menu: []).frame(width: 320), look))
            #expect(field == CGSize(width: 320, height: look.size.input))
        }
    }

    @Test("chips, badges and keycaps follow 5.8")
    func chips() throws {
        #expect(
            Chip.appearance(.neutral, clickable: false, state: .normal)
                == Appearance(fill: .surface, outline: .borderSubtle, foreground: .text))
        #expect(
            Chip.appearance(.quiet, clickable: false, state: .normal)
                == Appearance(outline: .border, foreground: .textMuted))
        let soft: [(ChipVariant, LayerRole, ColorRole)] = [
            (.ok, .successSoft, .success), (.warn, .warningSoft, .warning),
            (.err, .errorSoft, .error), (.accent, .accentSoft, .accent),
        ]
        for (variant, layer, mark) in soft {
            #expect(
                Chip.appearance(variant, clickable: false, state: .normal)
                    == Appearance(layers: [layer], foreground: .text))
            #expect(variant.markRole == mark)
        }
        #expect(
            Chip.appearance(.neutral, clickable: true, state: .hovered)
                == Appearance(
                    fill: .surface, layers: [.hover], outline: .borderStrong, foreground: .text))
        #expect(
            Chip.appearance(.neutral, clickable: true, state: .selected)
                == Appearance(
                    fill: .surface, layers: [.accentSoft], outline: .accent, foreground: .text))
        // The fit verdicts of 5.10.
        #expect(FitVerdict.fits.variant == .ok && FitVerdict.fits.mark == .glyph(.check))
        #expect(FitVerdict.tight.variant == .warn && FitVerdict.tight.mark == .icon(.alert))
        #expect(FitVerdict.tooBig.variant == .err && FitVerdict.tooBig.mark == .glyph(.cross))
        #expect(FitVerdict.checking.variant == .quiet && FitVerdict.checking.mark == .spinner)
        #expect(FitVerdict.unknown.variant == .quiet && FitVerdict.unknown.word == "Unknown")
        // Badges.
        #expect(Badge.text(count: 7) == "7")
        #expect(Badge.text(count: 99) == "99")
        #expect(Badge.text(count: 100) == "99+")
        #expect(
            Badge.appearance(.neutral) == Appearance(layers: [.selected], foreground: .textMuted))
        #expect(Badge.appearance(.accent) == Appearance(layers: [.accentSoft], foreground: .text))
        #expect(Badge.appearance(.warning) == Appearance(layers: [.warningSoft], foreground: .text))
        for look in sampleLooks {
            #expect(try #require(renderedSize(Chip("Fits"), look)).height == look.fixed.chip)
            #expect(
                try #require(renderedSize(Chip.preset("Custom", isSelected: false) {}, look)).height
                    == look.scaled(28))
            // 16 high and at least 16 wide; a digit and the side padding of 5 make it wider.
            let badge = try #require(renderedSize(Badge(count: 3), look))
            #expect(badge.height == look.fixed.badge && badge.width >= look.fixed.badge)
            let wide = try #require(renderedSize(Badge(count: 140), look))
            #expect(wide.height == look.fixed.badge && wide.width > badge.width)
            let keycap = try #require(renderedSize(Keycap("1"), look))
            #expect(keycap == CGSize(width: look.scaled(18), height: look.scaled(18)))
        }
    }

    @Test("a picker with no value shows its placeholder, also as its value (5.5)")
    func pickerPlaceholder() {
        #expect(
            LowPicker.shown(label: "", placeholder: "Choose a model") == ("Choose a model", true))
        #expect(
            LowPicker.shown(label: "bonsai", placeholder: "Choose a model") == ("bonsai", false))
        #expect(LowPicker.shown(label: "", placeholder: nil) == ("", false))
    }

    @Test("stat tiles: an unknown value is a dash, the note is two lines (5.10)")
    func statTiles() {
        #expect(StatTile.shownValue(nil) == "—")
        #expect(StatTile.shownValue("") == "—")
        #expect(StatTile.noteLines(["one"]) == ["one", ""])
        #expect(StatTile.noteLines(["a", "b", "c"]) == ["a", "b"])
        let d = StatTile.descriptor("Cost", value: "$4.12", note: ["12 sessions"])
        #expect(d == A11yDescriptor(.group, "Cost", value: "$4.12, 12 sessions"))
        let s = StatTile.descriptor(
            "Cost", value: nil, note: [], isSelector: true, isSelected: true)
        #expect(s == A11yDescriptor(.button, "Cost", value: "—", state: .selected))
    }

    @Test("stacked bars: whole points, at least 2, gaps taken out, as egui's stack_widths")
    func stackedBars() {
        let parts = [
            StackedPart("System", value: 4200, shown: "4.2K"),
            StackedPart("Tools", value: 10, shown: "10"),
            StackedPart("None", value: 0, shown: "0"),
            StackedPart("Messages", value: 9800, shown: "9.8K", isLive: true),
        ]
        let w = StackedBar.segmentWidths(parts, total: 65_536, width: 300)
        #expect(w.count == 4)
        #expect(w[1] == StackedBar.minSegment)
        #expect(w[2] == 0)
        #expect(w.allSatisfy { $0 == $0.rounded() })
        #expect(w.reduce(0, +) + 2 * StackedBar.gap <= 300)
        #expect(StackedBar.segmentWidths(Array(parts.prefix(1)), width: 120) == [120])
        #expect(StackedBar.share(parts[0], of: parts, total: 65_536) == "6 %")
    }

    @Test("the load sequence draws five host stages in four segments")
    func loadSegments() {
        #expect(LoadSegment.of(nil) == .start)
        #expect(LoadSegment.of(.start) == .start)
        #expect(LoadSegment.of(.read) == .read)
        #expect(LoadSegment.of(.weights) == .load)
        #expect(LoadSegment.of(.setup) == .load)
        #expect(LoadSegment.of(.warm) == .warm)
        #expect(
            LoadSequence.words(model: "bonsai", detail: " · needs 2.9 of 4.4 GB")
                == "Loading bonsai · needs 2.9 of 4.4 GB")
    }
}
