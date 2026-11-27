import SwiftUI
import Testing

@testable import LowUI

private enum Pick: Hashable { case a, b, c, d }

@MainActor
@Suite("Segmented controls, tabs, toggles, radio cards, fields")
struct ComponentsInputsTests {
    @Test("segments follow 5.4; the control is control high")
    func segmented() throws {
        #expect(
            Segmented<Pick>.appearance(isSelected: true, isHovered: false, isEnabled: true)
                == Appearance(fill: .overlay, outline: .border, foreground: .textStrong))
        #expect(
            Segmented<Pick>.appearance(isSelected: false, isHovered: false, isEnabled: true)
                == Appearance(foreground: .textMuted))
        #expect(
            Segmented<Pick>.appearance(isSelected: false, isHovered: true, isEnabled: true)
                == Appearance(foreground: .text))
        #expect(
            Segmented<Pick>.appearance(isSelected: true, isHovered: false, isEnabled: false)
                == Appearance(outline: .borderSubtle, foreground: .textDisabled))
        #expect(
            Segmented<Pick>.appearance(isSelected: false, isHovered: false, isEnabled: false)
                == Appearance(foreground: .textDisabled))
        for look in sampleLooks {
            let view = Segmented(
                "View", selection: .constant(Pick.a),
                segments: [Segment(.a, "Rich", icon: .chat), Segment(.b, "Terminal")])
            #expect(try #require(renderedSize(view, look)).height == look.size.control)
        }
    }

    @Test("the arrow keys move to the next enabled segment, and stop at the ends")
    func steps() {
        let values: [Pick] = [.a, .b, .c, .d]
        let enabled = [true, false, true, true]
        func step(_ from: Pick, _ move: SegmentMove) -> Pick? {
            Segmented<Pick>.step(values, enabled: enabled, from: from, by: move)
        }
        #expect(step(.a, .next) == .c)
        #expect(step(.c, .previous) == .a)
        #expect(step(.d, .next) == nil)
        #expect(step(.a, .previous) == nil)
        #expect(step(.c, .first) == .a)
        #expect(step(.a, .last) == .d)
    }

    @Test("tabs follow 5.12: tab_bar high, the selected label text_strong")
    func tabs() throws {
        #expect(TabBar<Pick>.labelRole(isSelected: true, isHovered: false) == .textStrong)
        #expect(TabBar<Pick>.labelRole(isSelected: false, isHovered: true) == .text)
        #expect(TabBar<Pick>.labelRole(isSelected: false, isHovered: false) == .textMuted)
        for look in sampleLooks {
            let bar = TabBar(
                "Inspector", selection: .constant(Pick.a),
                tabs: [TabItem(.a, "Changes", badge: "2"), TabItem(.b, "Plan")]
            )
            .frame(width: 360)
            #expect(try #require(renderedSize(bar, look)).height == look.size.tabBar)
        }
    }

    @Test("toggles, checkboxes and radios follow the table of 5.7")
    func toggles() throws {
        typealias T = ToggleAppearance
        #expect(
            LowToggle.appearance(isOn: false, state: .normal)
                == T(fill: nil, outline: .borderStrong, mark: .textMuted))
        #expect(
            LowToggle.appearance(isOn: false, state: .hovered)
                == T(fill: nil, outline: .borderStrong, mark: .text))
        #expect(
            LowToggle.appearance(isOn: true, state: .normal)
                == T(fill: .accent, outline: nil, mark: .onAccent))
        #expect(LowToggle.appearance(isOn: true, state: .hovered).fill == .accentHover)
        #expect(
            LowToggle.appearance(isOn: true, state: .disabled)
                == T(fill: nil, outline: .borderSubtle, mark: .textDisabled))
        #expect(
            Checkbox.appearance(isOn: false, isMixed: false, state: .normal)
                == T(fill: nil, outline: .borderStrong, mark: nil))
        #expect(
            Checkbox.appearance(isOn: false, isMixed: false, state: .hovered).outline == .textMuted)
        #expect(
            Checkbox.appearance(isOn: true, isMixed: false, state: .normal)
                == T(fill: .accent, outline: nil, mark: .onAccent))
        #expect(Checkbox.appearance(isOn: false, isMixed: true, state: .normal).mark == .onAccent)
        #expect(
            Checkbox.appearance(isOn: true, isMixed: false, state: .disabled).outline
                == .borderSubtle)
        #expect(
            Radio.appearance(isOn: false, state: .normal)
                == T(fill: nil, outline: .borderStrong, mark: nil))
        #expect(
            Radio.appearance(isOn: true, state: .normal)
                == T(fill: nil, outline: .accent, mark: .accent))
        #expect(Radio.appearance(isOn: false, state: .disabled).outline == .borderSubtle)
        for look in sampleLooks {
            let toggle = try #require(
                renderedSize(LowToggle("x", isOn: .constant(true), labelHidden: true), look))
            #expect(toggle == CGSize(width: look.scaled(32), height: look.scaled(18)))
            let box = try #require(
                renderedSize(Checkbox("x", isOn: .constant(true), labelHidden: true), look))
            #expect(box == CGSize(width: look.scaled(16), height: look.scaled(16)))
            let radio = try #require(renderedSize(Radio(isOn: true), look))
            #expect(radio == CGSize(width: look.scaled(16), height: look.scaled(16)))
        }
    }

    @Test("radio cards: border_strong when hovered, accent and accent_soft when selected")
    func radioCards() {
        #expect(
            RadioCard.appearance(state: .normal)
                == Appearance(fill: .surface, outline: .border, foreground: .text))
        #expect(RadioCard.appearance(state: .hovered).outline == .borderStrong)
        #expect(
            RadioCard.appearance(state: .selected)
                == Appearance(
                    fill: .surface, layers: [.accentSoft], outline: .accent, foreground: .text))
    }

    @Test("fields follow 5.6: input high, control when small, outlines by state")
    func fields() throws {
        #expect(
            FieldLook.appearance(state: .normal)
                == Appearance(fill: .surface, outline: .border, foreground: .text))
        #expect(FieldLook.appearance(state: .hovered).outline == .borderStrong)
        #expect(FieldLook.appearance(state: .focused).outline == .accent)
        #expect(FieldLook.appearance(state: .error).outline == .error)
        #expect(
            FieldLook.appearance(state: .disabled)
                == Appearance(outline: .borderSubtle, foreground: .textDisabled))
        #expect(
            FieldLook.appearance(state: .normal, isReadOnly: true)
                == Appearance(outline: .borderSubtle, foreground: .text))
        for look in sampleLooks {
            let field = LowField(name: "Address", text: .constant("x")).frame(width: 200)
            #expect(try #require(renderedSize(field, look)).height == look.size.input)
            let small = LowField(name: "Address", text: .constant("x"), size: .small).frame(
                width: 200)
            #expect(try #require(renderedSize(small, look)).height == look.size.control)
            let search = SearchField("Search sessions", text: .constant("")).frame(width: 200)
            #expect(try #require(renderedSize(search, look)).height == look.size.control)
            let shortcut = ShortcutField(
                "Toggle sidebar", chord: .constant(KeyChord(.character("b"), .command)))
            #expect(try #require(renderedSize(shortcut, look)).height == look.size.input)
        }
    }

    @Test("number fields step by 1, by 10 with Shift, within range; out of range is an error")
    func numbers() {
        #expect(NumberField.step(10, up: true, shift: false, range: 0...100) == 11)
        #expect(NumberField.step(10, up: false, shift: true, range: 0...100) == 0)
        #expect(NumberField.step(95, up: true, shift: true, range: 0...100) == 100)
        #expect(NumberField.error("64", range: 1...128, unit: "K") == nil)
        #expect(NumberField.error("0", range: 1...128, unit: "K") == "1 to 128 K")
        #expect(NumberField.error("abc", range: 1...128, unit: "K") == "1 to 128 K")
    }

    @Test("shortcut capture: Esc cancels, Backspace clears, any other chord is taken")
    func shortcuts() {
        #expect(ShortcutField.outcome(KeyChord(.escape)) == .cancel)
        #expect(ShortcutField.outcome(KeyChord(.backspace)) == .clear)
        let deny = KeyChord(.backspace, [.shift, .command])
        #expect(ShortcutField.outcome(deny) == .take(deny))
        #expect(ShortcutField.outcome(nil) == .ignore)
        #expect(ShortcutField.conflictText("Toggle sidebar") == "Used by Toggle sidebar")
        #expect(ShortcutField.prompt == "Press keys")
        #expect(
            ShortcutField.descriptor("Toggle sidebar", chord: deny, capturing: false).value == "⇧⌘⌫"
        )
        #expect(SecretField.eyeName(shown: false) == "Show key")
        #expect(SecretField.eyeName(shown: true) == "Hide key")
    }
}
