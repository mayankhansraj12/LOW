import AppKit
import QuartzCore
import SwiftUI

/// A change of theme cross-fades the whole window over 200 ms (plan-frontier 1.7 #19): when
/// the palette changes, a `CATransition` on the window's content layer makes the render
/// server fade from the old frame to the new one, so the app draws nothing extra. At once
/// when motion is reduced.
public struct ThemeFade: View {
    let look: Look
    @Environment(\.accessibilityReduceMotion) private var systemReduceMotion

    public init(look: Look) {
        self.look = look
    }

    /// The fade's length.
    static let seconds = 0.2

    public var body: some View {
        ThemeFadeProbe(
            palette: look.palette, fades: !look.reducesMotion && !systemReduceMotion
        )
        .frame(width: 0, height: 0)
        .accessibilityHidden(true)
    }
}

private struct ThemeFadeProbe: NSViewRepresentable {
    let palette: Palette
    let fades: Bool

    final class Coordinator {
        var palette: Palette?
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSView {
        context.coordinator.palette = palette
        return NSView()
    }

    func updateNSView(_ view: NSView, context: Context) {
        defer { context.coordinator.palette = palette }
        guard fades, let old = context.coordinator.palette, old != palette,
            let layer = view.window?.contentView?.layer
        else { return }
        let fade = CATransition()
        fade.type = .fade
        fade.duration = ThemeFade.seconds
        fade.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        layer.add(fade, forKey: kCATransition)
    }
}
