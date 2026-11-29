import SwiftUI

/// The launch animation (ui-spec 6.14, plan-frontier 2.5): the mark's 910 dots spiral in
/// from the corners (the 2x map, `intro-vectors.json`'s algorithm), lock into the solid
/// mark, then dock into the sidebar's brand row while the interface fades in beneath.
///
/// Seam S2 gives the place `LowApp` shows it; the MAC lane draws it, in a `Canvas` inside
/// a `TimelineView(.animation)` that exists only while it runs, then
/// `matchedGeometryEffect` into the brand row. Until then it ends on appearing and draws
/// nothing. A click or a key jumps to the docked state within 120 ms; the reduced tier is a
/// 200 ms fade of the still mark; low-memory mode and `--self-test` (but its `launch` case)
/// leave it out.
public struct LaunchOverlay: View {
    /// Called once, when it has ended: the app removes the overlay.
    private let onEnd: () -> Void

    public init(onEnd: @escaping () -> Void) {
        self.onEnd = onEnd
    }

    public var body: some View {
        Color.clear
            .allowsHitTesting(false)
            .accessibilityHidden(true)
            .onAppear(perform: onEnd)
    }
}
